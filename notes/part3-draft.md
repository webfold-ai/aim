# PLANNER A — Part 3 of 10: as_of(timestamp) and the ref log

Operately document part: 3 of 10. Bound task: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Project: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Date: 2026-10-07. Evidence labels: REAL (re-read against primary source on 2026-10-07), PARTIAL, ABSENT, UNVERIFIED.

## 1. The gap (matrix doc B7oxsbIuVr37WjLWEze2mb)

Time travel: PARTIAL (checkout by hash; no as_of(timestamp)). The matrix marks this as stage 5 of the staged plan: as_of(timestamp), then git bridge.

## 2. What lorelake already has for time

The Note struct (lib.rs:3520-3560) carries timestamp: i64 (seconds since Unix epoch). The Note is deliberately OUTSIDE Version — folding timestamp into Version::content_hash would break content-addressing (every save would produce a new hash even for identical content). The note is an annotation keyed by version hash.

The log() and log_from() methods (lib.rs:4075-4110) walk the parent chain and return LogEntry { version, parent, total_bytes, note }. Each LogEntry can carry a Note with a timestamp. So the raw material for as_of exists: a history walk yields a sequence of (version, timestamp) pairs.

## 3. What is missing for as_of(timestamp)

An as_of(timestamp) query needs: given a timestamp T, find the version V such that V is the newest version on the branch with note.timestamp <= T. This requires:
1. A timestamp index: a sorted structure mapping timestamp -> version for each branch.
2. A monotone commit time guarantee: timestamps are non-decreasing along the parent chain (or a policy for handling violations).
3. Read-at-version on every face: given V, read rows/edges/posting/counts/vector as of V.

Lorelake has none of these. They are the deliverable of this section.

## 4. Monotone commit time

The owner rule: commit time is monotone non-decreasing along any parent chain. This is a policy, not a physical law — clocks can skew. The policy options:

1. **Wall-clock with skew tolerance**: accept system timestamps, reject a commit whose timestamp is older than its parent's timestamp minus a skew bound (default 5 seconds). Simple, but vulnerable to clock jumps.

2. **Hybrid Logical Clock (HLC)**: combine physical time with a logical counter. Each commit records (physical_ms, logical). If physical time regresses, increment logical. This gives total ordering without requiring synchronized clocks. Recommended.

3. **Lamport clock**: purely logical counter. No relation to wall-clock time; useless for as_of(timestamp) queries from external systems.

Recommendation: HLC. It preserves wall-clock ordering when clocks are sane, degrades to logical ordering when they are not, and is the standard for distributed systems (CockroachDB, YugabyteDB use HLC variants).

## 5. The clock-skew policy

- Each writer maintains an HLC. On commit: hl = max(local_physical, parent_hl.physical); if hl == parent_hl.physical then logical = parent_hl.logical + 1 else logical = 0.
- The HLC is stored in the Note (extend Note with hlc_physical: i64, hlc_logical: u32). This is an annotation change, not a Version change — content_hash is unaffected.
- Skew bound: if local_physical < parent_hl.physical - skew_bound_ms (default 5000ms), the writer refuses to commit and returns a ClockSkew error. This prevents a writer with a badly skewed clock from creating a commit that appears to be in the past.
- as_of(timestamp) uses the physical component of the HLC.

## 6. The timestamp index

A new face: timestamp_index: Table<(RefName, HlcPhysical), VersionHash>. On each commit, an entry is added mapping (branch, hlc_physical) -> version_hash. The table is sorted by (RefName, HlcPhysical), so as_of is a range scan:

```rust
// Sketch only
pub fn as_of(&self, ref_name: &str, timestamp: i64) -> Option<String> {
    // Find the newest version on ref_name with hlc_physical <= timestamp
    let mut candidates = self.timestamp_index
        .range((ref_name.to_string(), 0)..=(ref_name.to_string(), timestamp))
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(_, hlc)| *hlc);
    candidates.last().map(|(_, v)| v.clone())
}
```

Cost: O(log N) for the range scan + O(K) for K versions at the same physical millisecond (rare; the logical counter disambiguates).

## 7. Read-at-version on every face

Given a version hash V, every face must be readable as of V. The faces store their state in hashtrinity Tables. A version's faces are determined by the version's TOC (Table of Contents) — the set of index segments co-located with the version. For row-level reads, the situation is more subtle: the row face (Table<RowKey, String>) is not versioned per-commit; it is the CURRENT state of the lake.

This is the core design decision for as_of on the row face. Options:

1. **Full snapshot per commit**: every commit stores a complete copy of the row face. Simple, correct, but O(N) space per commit where N = total rows. Unacceptable for a database.

2. **Delta per commit (copy-on-write)**: each commit stores only the rows that changed. Reading as_of V requires walking the parent chain and applying deltas. This is the git model (trees/blobs). Space-efficient but read-amplified: as_of reads are O(depth) in the worst case.

3. **MVCC with garbage collection**: maintain a chain of row versions, GC'd when no live snapshot references them. This is the Rivet sangstore model (BTreeMap<Vec<u8>, Chain> where Chain is ascending (commit_version, Option<Arc<[u8]>>)). Space-efficient and read-constant, but requires a GC policy.

Recommendation: option 3 (MVCC), matching the Rivet sangstore design. The row face becomes Table<RowKey, Chain> where Chain is a small vector of (commit_hlc, Option<RowValue>). None is a tombstone. A read at version V finds the newest entry with commit_hlc <= V's HLC.

The posting/vector/edge/counts faces are index faces — they can be rebuilt from the row face at any version (the derived-state engine of PLANNER B). For as_of queries that only need indexed access, the index segments in the version's TOC are already versioned (each version carries its own TOC). So the posting/vector faces do NOT need MVCC; they need only the TOC-based read that lorelake already has (read_segment, lib.rs:3832).

The row face is the only face that needs MVCC. The edge face (Table<(String, String), Relationship>) also stores entity data and needs MVCC. The counts face is derived (from rows) and rebuildable. The log face is append-only and already time-ordered.

## 8. Snapshot-pinned reads

A snapshot-pinned read holds a reference to a specific version V and reads the row face as of V. This requires preventing GC from collecting the versions that V references. The Rivet sangstore design uses a refcount: Snapshot { store, version } registers its version in a refcounted BTreeMap<u64, usize> and deregisters on Drop. The same pattern applies:

```rust
// Sketch only
pub struct Snapshot<'a> {
    lake: &'a Lorelake,
    version: String,
    hlc: Hlc,
}

impl<'a> Snapshot<'a> {
    pub fn get_row(&self, key: &RowKey) -> Option<&RowValue> {
        self.lake.rows.get(key)
            .and_then(|chain| chain.newest_at_or_before(&self.hlc))
    }
    pub fn get_edge(&self, from: &str, to: &str) -> Option<&Relationship> {
        self.lake.edges.get(&(from.to_string(), to.to_string()))
            .and_then(|chain| chain.newest_at_or_before(&self.hlc))
    }
}

// Drop impl deregisters the version from the GC refcount.
```

## 9. The ref log

The ref log is a new face: ref_log: Log<RefLogEntry> where RefLogEntry { ref_name, old_version: Option<String>, new_version: String, hlc: Hlc, actor: String, action: RefAction }. RefAction is one of Create, Update, Delete, Merge. The ref log is append-only and provides:
- Audit trail for every ref change
- Recovery: if a ref is corrupted, the log can reconstruct the expected state
- Time travel for refs: as_of on a ref name finds the version that the ref pointed at at time T

## 10. Rust type sketches

```rust
pub struct Hlc { physical_ms: i64, logical: u32 }

impl Hlc {
    pub fn advance(&mut self, parent: &Hlc) -> Result<Self, ClockSkewError>;
    pub fn compare(&self, other: &Hlc) -> Ordering;
}

pub struct NoteV2 {
    pub timestamp: i64,        // physical wall-clock, for humans
    pub hlc: Hlc,             // total ordering
    pub author: String,
    pub message: String,
}

pub struct RefLogEntry {
    pub ref_name: String,
    pub old_version: Option<String>,
    pub new_version: String,
    pub hlc: Hlc,
    pub actor: String,
    pub action: RefAction,
}

pub enum RefAction { Create, Update, Delete, Merge }

pub trait TimeTravel {
    fn as_of(&self, ref_name: &str, timestamp: i64) -> Option<String>;
    fn as_of_hlc(&self, ref_name: &str, hlc: &Hlc) -> Option<String>;
    fn snapshot(&self, version: &str) -> Snapshot;
}

pub trait MvccRowFace {
    fn get_at(&self, key: &RowKey, hlc: &Hlc) -> Option<&RowValue>;
    fn put_at(&mut self, key: RowKey, value: RowValue, hlc: Hlc);
    fn delete_at(&mut self, key: &RowKey, hlc: Hlc);
    fn gc(&mut self, horizon: &Hlc);
}
```

## 11. Lean theorem STATEMENTS for time travel

```lean
-- T16: as_of finds the newest version at or before the given time
theorem as_of_finds_newest
    (lake : Lake) (ref_name : String) (t : Int) :
    ∀ v, as_of lake ref_name t = some v →
      note(lake, v).hlc.physical ≤ t ∧
      (∀ v', note(lake, v').hlc.physical ≤ t →
        note(lake, v').hlc.physical ≤ note(lake, v).hlc.physical)

-- T17: HLC is monotone along parent chains
theorem hlc_monotone
    (lake : Lake) (child parent : String) :
    parent ∈ parents(lake, child) →
    hlc(lake, parent) ≤ hlc(lake, child)

-- T18: snapshot reads are stable
theorem snapshot_stable
    (lake : Lake) (snapshot_version : String) (key : RowKey) :
    let snap = snapshot lake snapshot_version in
    ∀ lake', lake' = commit lake (some unrelated change) →
      get_at snap key = get_at (snapshot lake' snapshot_version) key
```

Negative controls:
- T16: an as_of that returns a version newer than the timestamp fails the test.
- T17: an HLC that allows a child to have an older timestamp than its parent fails the test.
- T18: a snapshot whose reads change after an unrelated commit fails the test.

## 12. Negative controls for the time layer

1. **as_of correctness**: Commit versions V1 (t=100), V2 (t=200), V3 (t=300). as_of(t=250) must return V2. Inject a defect that returns V3. Test goes RED.

2. **HLC monotonicity**: Commit with a parent whose HLC is (200, 0). Attempt a child commit with local physical time 100. Must be rejected (ClockSkew). Inject a defect that accepts it. Test goes RED.

3. **Snapshot stability**: Take a snapshot at V2. Commit V3 (unrelated change). Read through the snapshot. Must return V2's state. Inject a defect that reads latest. Test goes RED.

4. **GC safety**: Take a snapshot at V2. Run GC with horizon = V3's HLC. Read through the snapshot. Must still return V2's state. Inject a defect that GC collects V2's versions. Test goes RED.

5. **Ref log audit**: Update a ref. Check ref log has an entry with old and new versions. Inject a defect that skips the log. Test goes RED.

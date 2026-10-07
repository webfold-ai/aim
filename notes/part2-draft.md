# PLANNER A — Part 2 of 10: Typed three-way row merge

Operately document part: 2 of 10. Bound task: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Project: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Date: 2026-10-07. Evidence labels: REAL (re-read against primary source on 2026-10-07), PARTIAL, ABSENT, UNVERIFIED.

## 1. The protocol to port (Omnigraph merge.md, read 2026-10-07)

Omnigraph's branch_merge performs a graph-level three-way merge from source branch into target branch. The protocol has four layers:

### 1.1 Per-table route classifier (merge.md "Per-table decision")

For every table lifetime present in the accepted catalogs, merge compares: the table visible at merge base, the source result, the current target result. Stable table/incarnation identity decides whether entries belong to the same lifetime. Aliases and paths are not merge identity. A rename preserves a lifetime; drop/re-add is a different declaration.

The classifier chooses one of four routes:
1. **No change**: source contributes nothing.
2. **Pointer adoption**: target still equals base and the exact source table state can become the target's visible pointer without copying rows.
3. **Proven insertion replay**: target still permits data replay and the complete retained source interval proves a contiguous sequence of exact-ID, insertion-only transactions.
4. **General merge**: compare base/source/target through proven lineage candidates or an ordered full walk, and stage the selected delta.

An optimization miss is not a merge failure. Missing transaction history, unknown certificate fields, or an unfamiliar Lance shape falls back to the general route.

### 1.2 The seven conflict types (merge.md "Conflicts")

The engine reports structured conflict kinds, never silently picks a winner:

1. **DivergentInsert**: Both branches inserted the same id.
2. **DivergentUpdate**: Both branches updated the same entity differently.
3. **DeleteVsUpdate**: One branch deleted an entity the other updated.
4. **OrphanEdge**: The result would contain an edge whose endpoint was deleted.
5. **UniqueViolation**: The result would violate uniqueness.
6. **CardinalityViolation**: The result would violate edge cardinality.
7. **ValueConstraintViolation**: The result would violate an enum, range, or other value constraint.

Each conflict identifies the affected type and, when applicable, entity id. The HTTP layer maps structured result to public 409 representation.

### 1.3 Single-visibility-point CAS (writes.md "The protocol")

Every successful graph-content write has one visibility point: a conditional __manifest publication. Table effects happen earlier, but as detached Lance commits of the pinned base that nothing references until that publication. An error before the manifest CAS leaves the graph unchanged: the detached versions are unpublished staging, which cleanup's collector reclaims once their recorded publication authority is provably gone. The caller retries from a fresh snapshot. A successful publication is the whole write: no table effect has post-publication work.

Captured authority: open_write_txn captures one immutable WriteTxn containing accepted schema/catalog, target graph branch, optional graph head, native branch identity, table-incarnation identities, and expected table versions. Every planning and validation step uses that view.

Finalization gate order: (1) schema gate — shared permit for ordinary writers; (2) target branch; (3) touched (table identity, physical branch) entries in deterministic order; (4) coordinator publication.

A writer whose captured snapshot predates another publication loses the CAS and reprepares (ReadSetChanged).

### 1.4 Ordered cursor for general merges (ordered_cursor.rs)

Two-phase id-ordered walk that never sorts payload columns:
- Phase 1: narrow ordered scan sorts only id + _rowid + _rowaddr (8,192 rows and 32 MiB per decoded batch as targets).
- Phase 2: sorted keys hydrated back into complete rows in bounded chunks via unordered, fragment-scoped scan filtered to the chunk's exact _rowaddr set against the same pinned dataset.
- Every retained batch is compacted and hard-charged as it streams; a chunk that crosses the 64 MiB retained ceiling is dropped mid-stream and retried with half the rows.
- Peak hydration memory is the ceiling plus one in-flight scanner batch for any row-width shape.
- Blob columns hydrate as descriptors; Blob-bearing rows materialized under same operation budget.
- Selected new IDs stage as strict inserts, existing IDs as known-present updates, removals as deletes.
- Logical conflicts computed before effects. Value constraints, uniqueness, referential integrity, cardinality run through shared validator against target plus complete selected delta.

## 2. The port onto lorelake chunks/manifests

### 2.1 The route classifier mapped to lorelake

| Omnigraph route | Lorelake condition | Cost class |
|---|---|---|
| No change | diff(base, source) is empty (lib.rs:4135) | O(1) manifest read |
| Pointer adoption | target == base (resolve_ref equality) and source version exists | Metadata-only: refs.put(name, source_hash) |
| Proven insertion replay | source history is a chain of commit_if_changed calls with no deletions (lib.rs:4040) | O(K) transaction records, K <= 1024 |
| General merge | merge_base exists (lib.rs:3975) and both sides diverged | Three ordered scans (base, source, target) |

The proven insertion replay route replaces Omnigraph's insert_absence="v1" certificate with lorelake's native content-addressing: a commit_if_changed that returns Some(hash) proves the content differed; a chain of such commits with monotonically increasing parents proves insertion-only. No separate certificate needed — the content hash IS the certificate.

### 2.2 The typed conflict taxonomy mapped to lorelake faces

Lorelake has five faces (lib.rs:3610): rows, edges, posting, counts, log. The seven Omnigraph conflict types map to face-level predicates:

| Conflict type | Face | Detection predicate |
|---|---|---|
| DivergentInsert | rows | Row key exists on both sides, absent from base, different values |
| DivergentUpdate | rows | Row key exists on base and both sides, different values on each |
| DeleteVsUpdate | rows | Row key exists on base, absent from one side, modified on other |
| OrphanEdge | edges | Edge references a row key deleted on the merged side |
| UniqueViolation | rows + schema | Two rows with same unique field value in merged result |
| CardinalityViolation | edges + schema | Edge count for (src,dst) type exceeds max_cardinality |
| ValueConstraintViolation | rows + schema | Row value violates enum/range/check constraint |

The schema predicates (unique, cardinality, value constraint) require a typed schema layer that lorelake does not currently have. The matrix doc (B7oxsbIuVr37WjLWEze2mb) marks typed schema as PARTIAL (lib.rs:9700 has SchemaField/FieldConstraint). The merge layer reads constraints from the schema face and applies them during the validation phase.

### 2.3 What replaces Lance

- Fragment lineage -> content-addressed chunk diff (lib.rs:4135)
- MergeInsert join -> hashtrinity Table face merge (row key = Coord)
- Spill context -> bounded hydration chunk (ordered cursor equivalent, Part 2.4)
- Native refs -> lorelake refs (content-addressed strings)
- Detached commits -> unstaged versions (new version with parent = current head, not yet pointed to by ref)

### 2.4 The ordered cursor equivalent

The general merge route needs an ordered scan over rows. Lorelake rows are stored in hashtrinity Tables keyed by RowKey. The ordered cursor equivalent:

```rust
// Sketch only — signatures, not implementation.
pub struct OrderedRowCursor<'a> {
    lake: &'a Lorelake,
    version: &'a str,
    face: FaceKind,           // Rows | Edges | Posting | Counts
    key_batch: Vec<RowKey>,   // narrow ordered scan: keys only
    key_pos: usize,
    hydrated: Option<HydratedChunk>,
    chunk_ceiling_bytes: usize,  // 64 MiB, matching Omnigraph
}

impl<'a> OrderedRowCursor<'a> {
    pub async fn open(lake: &'a Lorelake, version: &'a str, face: FaceKind) -> Result<Self>;
    pub async fn next(&mut self) -> Result<Option<Row>>;      // one complete row
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<Row>>>; // bounded chunk
}
```

The narrow scan reads row keys in sorted order (hashtrinity Table keys are Coord-sortable). Hydration reads full row values in chunks bounded by 64 MiB retained bytes. Over-budget chunk: drop mid-stream, halve row count, retry. This gives the same memory bound as Omnigraph without Lance.

## 3. Rust type/trait sketches (signatures only)

```rust
// The merge layer's public types.
pub enum MergeRoute {
    NoChange,
    PointerAdoption { source_version: String },
    ProvenInsertionReplay { chain: Vec<String> },
    GeneralMerge { base: String, source: String, target: String },
}

pub enum MergeConflict {
    DivergentInsert { face: FaceKind, key: RowKey, source_val: Value, target_val: Value },
    DivergentUpdate { face: FaceKind, key: RowKey, base_val: Value, source_val: Value, target_val: Value },
    DeleteVsUpdate { face: FaceKind, key: RowKey, deleted_on: BranchSide, updated_val: Value },
    OrphanEdge { edge_key: EdgeKey, missing_endpoint: RowKey },
    UniqueViolation { face: FaceKind, field: String, value: Value, existing_key: RowKey, new_key: RowKey },
    CardinalityViolation { edge_type: String, src: RowKey, dst: RowKey, count: usize, max: usize },
    ValueConstraintViolation { face: FaceKind, key: RowKey, field: String, value: Value, constraint: ConstraintDesc },
}

pub enum MergeOutcome {
    AlreadyUpToDate,
    FastForward { new_head: String },
    Merged { commit: String, conflicts: Vec<MergeConflict> },
    ConflictBlocked { conflicts: Vec<MergeConflict> },  // nothing published
}

pub trait MergeClassifier {
    fn classify(&self, lake: &Lorelake, base: &str, source: &str, target: &str) -> Result<MergeRoute>;
}

pub trait RowMerger {
    fn merge_rows(&self, base: &Table, source: &Table, target: &Table) -> Result<MergeResult, Vec<MergeConflict>>;
    fn merge_edges(&self, base: &Table, source: &Table, target: &Table, merged_rows: &Table) -> Result<MergeResult, Vec<MergeConflict>>;
    fn validate(&self, merged: &MergedFaces, schema: &Schema) -> Result<(), Vec<MergeConflict>>;
}

pub trait AtomicPublish {
    fn publish(&self, lake: &mut Lorelake, ref_name: &str, new_version: String, expected_head: Option<String>) -> Result<String, PublishError>;
    // expected_head = Some(current_head) => If-Match CAS
    // expected_head = None => If-None-Match create
}
```

## 4. The merge function's algebraic laws

The three-way merge function `merge(base, source, target)` satisfies:

1. **Commutativity on disjoint changes**: If source and target modify disjoint sets of row keys, then merge(base, source, target) = merge(base, target, source). The result is deterministic and independent of the order in which the two branches are presented.

2. **Idempotence**: merge(base, source, source) = source. If both sides are the same, the merge is a fast-forward (no new version created).

3. **Base preservation**: If source = base (no source changes), merge(base, base, target) = target. The target's state is preserved.

4. **Conflict completeness**: Every pair of divergent changes to the same row key produces exactly one conflict of the correct type (DivergentInsert, DivergentUpdate, or DeleteVsUpdate). No conflict is silently resolved.

5. **Conflict soundness**: Every reported conflict corresponds to a real divergence between source and target relative to base. No false positives.

6. **Associativity under merge-then-merge**: If A merges B producing M1, and M1 merges C producing M2, then merging A with (B merged with C) produces the same state (assuming no conflicts in either path). This is the semilattice property.

## 5. Lean theorem STATEMENTS (not proofs)

The following theorem statements are to be proven in Song/PostingIndex.lean or a new Song/RowMerge.lean. The statements are precise; the proofs are the implementation task.

```lean
-- T11: merge commutes on disjoint changes
theorem merge_commutes_on_disjoint
    (base source target : Face)
    (h_disjoint : ∀ k, changed source target k → ¬ changed target source k) :
    merge base source target = merge base target source

-- T12: conflicts are exactly the stated types (soundness)
theorem conflict_soundness
    (base source target : Face)
    (c : Conflict) :
    c ∈ conflicts base source target →
    match c with
    | DivergentInsert k => inserted source k ∧ inserted target k ∧ ¬ present base k
    | DivergentUpdate k => updated source k ∧ updated target k ∧ present base k
                         ∧ value source k ≠ value target k
    | DeleteVsUpdate k => (deleted source k ∧ updated target k) ∨ (deleted target k ∧ updated source k)
    | OrphanEdge e => references e k ∧ deleted (merge base source target) k
    | UniqueViolation f v => ∃ k1 k2, k1 ≠ k2 ∧ value merged f k1 = v ∧ value merged f k2 = v
    | CardinalityViolation t s d n mx => edge_count merged t s d = n ∧ n > mx
    | ValueConstraintViolation k f v c => violates c (value merged k f) v
    end

-- T13: conflicts are exactly the stated types (completeness)
theorem conflict_completeness
    (base source target : Face)
    (k : RowKey) :
    (inserted source k ∧ inserted target k ∧ ¬ present base k ∧ value source k ≠ value target k) →
      DivergentInsert k ∈ conflicts base source target
    -- analogous clauses for DivergentUpdate and DeleteVsUpdate

-- T14: merge is idempotent
theorem merge_idempotent (base source : Face) :
    merge base source source = source

-- T15: branch publish is atomic
theorem publish_atomic
    (lake : Lake) (ref_name : String) (new_version : String) (expected_head : Option String) :
    ∃! result, publish lake ref_name new_version expected_head = result
    ∧ (result = Ok _ → resolve_ref lake ref_name = some new_version)
    ∧ (result = Err _ → resolve_ref lake ref_name = expected_head)
```

The negative controls for each theorem:
- T11: a merge that picks source's value on a disputed key (violating commutativity) fails the test.
- T12: a merge that reports no conflict when both sides inserted the same key with different values fails the test.
- T13: a merge that reports a conflict when only one side changed a key fails the test.
- T14: a merge of identical branches that creates a new version fails the test.
- T15: a publish that leaves the ref pointing at the old version after a successful CAS fails the test.

## 6. Reusing the proven Song.PostingIndex/PostingQuery semilattice

The proven semilattice (PostingIndex.lean T1: merge_comm, merge_assoc, merge_idem; T2: docs_append, docs_perm; T8: docs_mono) applies directly to the posting face merge:

- Posting face merge = sorted union of doc-id lists = Song.PostingIndex.merge exactly.
- The shard-then-merge property (T2) means merging posting segments from two branches is equivalent to rebuilding from the union of both branch's inserts.
- The monotonicity property (T8) means appending postings from a merge never removes existing postings.

For the row face, the merge is not a pure semilattice union (divergent updates are not union-compatible). The row face merge is a three-way merge with conflict detection. For the posting face, the merge IS a semilattice union (no conflicts possible — postings are append-only). This asymmetry is important: the posting face can reuse the proven merge directly; the row face needs the new three-way algorithm.

## 7. Negative controls for the merge layer

1. **Disjoint-merge commutativity**: Create branches A and B from common base. A modifies row 1; B modifies row 2. Merge A into B and B into A. Assert identical result. Inject a defect that processes branches in order (A's changes override B's on any key). Test goes RED.

2. **Conflict soundness**: Create branches A and B from common base. Both modify row 1 to different values. Merge. Assert exactly one DivergentUpdate conflict on row 1. Inject a defect that silently picks A's value. Test goes RED (no conflict reported).

3. **Conflict completeness**: Create branches A and B from common base. A deletes row 1; B updates row 1. Merge. Assert exactly one DeleteVsUpdate conflict. Inject a defect that treats delete as no-op. Test goes RED.

4. **Idempotence**: Merge A with A. Assert result is A (no new version). Inject a defect that always creates a merge commit even for identical inputs. Test goes RED.

5. **Atomic publish**: Start a merge publish. Kill the process mid-publish (after chunks written, before ref CAS). Assert ref still points at pre-merge head. Restart. Assert merge can be retried cleanly. Inject a defect that writes the ref before chunks are durable. Test goes RED.

6. **Orphan edge**: Create branches A and B. A adds edge (X,Y); B deletes row X. Merge. Assert OrphanEdge conflict. Inject a defect that keeps the edge. Test goes RED.

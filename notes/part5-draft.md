# PLANNER A — Part 5 of 10: CRDT and op-log

Operately document part: 5 of 10. Bound task: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Project: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Date: 2026-10-07. Evidence labels: REAL (re-read against primary source on 2026-10-07), PARTIAL, ABSENT, UNVERIFIED.

## 1. The gap (matrix doc B7oxsbIuVr37WjLWEze2mb)

CRDT types and op-log: PARTIAL (max-CRDT only in ontology/conflicts.rs; gossip is opaque bytes). The matrix marks this as stage 6 of the staged plan: CRDT library (counter, OR-Set, sequence) over the op-log + objlog on S3; Rivet actor = replica via DatabaseDriver seam.

## 2. What already exists (ontology/conflicts.rs, read 2026-10-07)

The conflicts module has:
- ConflictKind::ScalarValueDivergence — two episodes assert different scalar values for the same entity property.
- detect_conflicts: find (entity, property) where two episodes assert different scalar values.
- resolve_by_max: max over LinearOrder is a CRDT (merge_max_converges). Takes ordering as caller-supplied function.
- Object/Array properties: set/accumulate merges already safe (merge_NB_converges/merge_BU_converges).
- Unsafe cases called out: bare LWW on scalar is NOT conflict-free (merge_B_order_matters counterexample).

This is a max-CRDT (also called LWW-register with a total order). It is ONE CRDT type. The library needs more.

## 3. The CRDT type library

### 3.1 Counter (G-Counter)

A grow-only counter. Each replica maintains its own count. Merge = max per replica. Total = sum of replica counts.

```rust
pub struct GCounter {
    counts: Table<ReplicaId, u64>,
}

impl GCounter {
    pub fn increment(&mut self, replica: ReplicaId, amount: u64);
    pub fn value(&self) -> u64;
    pub fn merge(&mut self, other: &GCounter);  // max per replica
}
```

Properties: commutative, associative, idempotent. Monotone non-decreasing.

### 3.2 LWW-Register (with unsafe cases called out)

A last-write-wins register carrying (timestamp, value). Merge = pick higher timestamp.

UNSAFE CASES (from ontology/conflicts.rs):
- Bare LWW without a total order on timestamps: if two replicas use incomparable timestamps, the result is order-dependent (merge_B_order_matters).
- Clock skew: if replica A's clock is ahead, A's writes always win, even if B's write is logically later.
- The register is not safe for human-authored content where "last write" is not the intended semantics (e.g., collaborative editing).

SAFE CASES:
- Machine-generated events with a single writer per key.
- Metrics, flags, and other data where overwriting is semantically correct.

### 3.3 OR-Set (observed-remove set)

An add-wins set. Each element has a unique tag. Remove deletes all observed tags. Merge = union of adds minus union of removes.

```rust
pub struct ORSet<T> {
    adds: Table<T, Set<Tag>>,
    removes: Table<T, Set<Tag>>,
}

impl<T> ORSet<T> {
    pub fn add(&mut self, element: T, tag: Tag);
    pub fn remove(&mut self, element: T);  // records observed tags as removed
    pub fn contains(&self, element: &T) -> bool;  // adds - removes
    pub fn merge(&mut self, other: &ORSet<T>);
}
```

Properties: add-wins (concurrent add and remove => add wins). Commutative, associative, idempotent.

### 3.4 Sequence/Text (RGA — Replicated Growable Array)

A collaborative text/sequence CRDT. Each character has a unique identifier (replica_id, sequence_number). Insert after a given identifier. Delete marks tombstone.

This is the hardest CRDT. The RGA (Replicated Growable Array) approach: identifiers form a total order; inserts place new elements between existing neighbors; merges converge because all replicas process the same insert set with the same ordering rule.

Alternative: skip sequence CRDT in v1; use the op-log for ordered events (the log face is already append-only). The sequence CRDT is only needed for collaborative editing, which is not a v1 use case.

Recommendation: implement G-Counter, LWW-Register, OR-Set in v1. Defer sequence/text to v2 (not needed for agent speculative context, which is branch-per-hypothesis, not collaborative editing).

### 3.5 Map

A map CRDT can be built from OR-Set for keys + LWW-Register for values. Each key has a set of (tag, value) pairs; the winning value is the one with the highest tag.

## 4. Delta-state vs op-based

Two CRDT propagation modes:

- **Op-based**: each operation is broadcast; replicas apply ops in causal order. Requires reliable broadcast with exactly-once delivery (or idempotent ops + dedup).
- **Delta-state**: periodically broadcast the full state delta (the set of changes since last sync). Replicas merge deltas. Requires merge function to be commutative, associative, idempotent.

Recommendation: delta-state. It matches lorelake's existing absorb() pattern (union of two lakes). The op-log records every operation for audit and replay; delta-state is the propagation mechanism.

## 5. How ops land in lorelake

The op-log is a new face: op_log: Log<Op>. Each op records:
```rust
pub struct Op {
    pub hlc: Hlc,
    pub replica: ReplicaId,
    pub crdt_type: CrdtType,      // Counter | LwwRegister | ORSet | Map
    pub key: RowKey,
    pub op: OpKind,               // Increment { amount } | Set { value, ts } | Add { element, tag } | Remove { element }
}
```

Ops are appended to the op_log. The CRDT state (the materialized Table) is updated synchronously. Periodically, the delta (ops since last sync) is broadcast to peers.

The op-log joins main through the policy gate: when a branch with CRDT ops is merged into main, the merge function applies the CRDT merge rules (not the three-way row merge). This is because CRDT state is not lineary versioned — it is a convergent state.

## 6. Causality: version vectors vs HLC

Version vectors track which ops each replica has seen. HLC provides a total order. For CRDT correctness:
- Delta-state merge needs only the merge function to be a semilattice — no causality tracking needed (the merge is order-independent).
- Op-based propagation needs causality: an op must not be applied before its dependencies. Version vectors track this.

Recommendation: use HLC for ordering (already in the design from Part 3). Delta-state propagation does not need version vectors. Op-based replay (for audit) uses the op_log's append order, which is a total order.

## 7. Compaction

The op_log grows unboundedly. Compaction policy:
1. After all live replicas have acknowledged a prefix of the op_log (via sync), that prefix can be truncated.
2. The CRDT state (materialized Table) is the compact form. A new replica can sync from the state + the uncompacted suffix.
3. The compaction is a background task, similar to the Rivet sangstore WAL compaction.

## 8. Rivet: actor = replica = branch

The Rivet fork (branch sang/agentos) has a DatabaseDriver trait with create_txn, run, txn_retry_limit, checkpoint, shutdown. The sangstore driver implements this with MVCC + WAL.

Mapping CRDT to Rivet:
- Each Rivet actor is a replica.
- Each actor's state includes the CRDT Tables (counter, OR-Set, etc.).
- The DatabaseDriver seam is where the CRDT merge plugs in: when two actors sync, the delta-state merge runs at the driver level.

What runs on SangStore today (from /home/ctown/projects/rivet/.orchestration/REVIEW-sangstore.md):
- In-memory MVCC: BTreeMap<Vec<u8>, Chain> where Chain = ascending (commit_version, Option<Arc<[u8]>>).
- WAL for durability.
- Snapshot isolation: reader pinned before a commit never sees it.
- GC does not drop a version a live snapshot needs.
- Conflict tracker: TransactionConflictTracker (shared code, not RocksDB's job).
- Known bugs fixed: snapshot stability, batch read-your-writes, atomic add 16 tasks 0 lost, WAL append mode, directory fsync after rename, reverse scan.

What runs on iotaDB (the target):
- The versioning plane (Part 1-4): versions, branches, merges, as_of, git bridge.
- The CRDT library (Part 5).
- The op-log on S3 (via the lake/ S3 loop).
- The objlog (object log): a higher-level log of domain events, stored as iotaDB versions.

## 9. The objlog

The objlog is a sequence of domain events stored as iotaDB versions. Each event is a commit. The objlog is NOT a CRDT — it is a linear log. It is used for:
- Agent action traces (who did what, when).
- Audit trails.
- Replay for debugging.

The objlog uses the append_indexed primitive (lib.rs:3770) for O(1) appends.

## 10. Rust type sketches

```rust
pub trait Crdt {
    type Value;
    fn merge(&mut self, other: &Self);
    fn value(&self) -> Self::Value;
}

pub struct GCounter { /* Table<ReplicaId, u64> */ }
pub struct LwwRegister<T> { /* Hlc + Option<T> */ }
pub struct ORSet<T> { /* adds/removes Tables */ }

pub trait OpLog {
    fn append(&mut self, op: Op);
    fn delta_since(&self, hlc: &Hlc) -> Vec<Op>;
    fn compact(&mut self, horizon: &Hlc);
}

pub trait ReplicaSync {
    fn push_delta(&mut self, to: ReplicaId, ops: Vec<Op>);
    fn pull_delta(&mut self, from: ReplicaId, since: &Hlc) -> Vec<Op>;
}
```

## 11. Lean theorem STATEMENTS for CRDT

```lean
-- T21: G-Counter merge is commutative, associative, idempotent
theorem gcounter_merge_comm (a b : GCounter) : merge a b = merge b a
theorem gcounter_merge_assoc (a b c : GCounter) : merge (merge a b) c = merge a (merge b c)
theorem gcounter_merge_idem (a : GCounter) : merge a a = a

-- T22: G-Counter value is monotone
theorem gcounter_value_mono (a b : GCounter) :
    value (merge a b) ≥ value a ∧ value (merge a b) ≥ value b

-- T23: OR-Set add-wins
theorem orset_add_wins (s1 s2 : ORSet T) (e : T) :
    added s1 e ∧ removed s2 e → contains (merge s1 s2) e

-- T24: LWW-Register convergence (with total order)
theorem lww_register_converges (r1 r2 : LwwRegister T) (h : TotalOrder Hlc) :
    merge r1 r2 = merge r2 r1
```

Negative controls:
- T21: a merge that sums instead of maxes fails idempotence.
- T22: a merge that loses counts fails monotonicity.
- T23: a merge where remove wins over concurrent add fails add-wins.
- T24: a merge that picks by wall-clock when clocks are skewed fails convergence.

## 12. Negative controls for the CRDT layer

1. **Counter convergence**: Two replicas increment different keys. Merge. Assert value = sum of both. Inject a defect that drops one replica's count. Test goes RED.

2. **OR-Set add-wins**: Replica A adds element X (tag T1). Replica B removes X (having seen no adds). Merge. Assert X is present. Inject a defect that processes removes after adds. Test goes RED.

3. **LWW convergence**: Two replicas set the same register with different HLCs. Merge in both orders. Assert same result. Inject a defect that uses wall-clock without logical counter. Test goes RED (order-dependent).

4. **Op-log compaction**: Compact the op-log up to HLC H. Assert all replicas that have seen H have consistent state. Inject a defect that compacts past an unacknowledged op. Test goes RED.

5. **Delta-state idempotence**: Apply the same delta twice. Assert state is unchanged after the second application. Inject a defect that double-counts. Test goes RED.

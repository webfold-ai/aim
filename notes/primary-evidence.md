# Primary evidence for PLANNER A (iotadb versioning and replication plane)

## sangdb lorelake (primary source: /home/ctown/projects/sangdb/src/lib.rs)

### Version (lib.rs:3365-3480 approx)
- pub struct Version { chunk_hashes: Vec<String>, parents: Vec<String>, total_bytes: usize, toc: Vec<IndexSegment> }
- content_hash() feeds chunk_hashes, parents (no separator), toc — content-addressed at version level
- parent() -> Option<&String> = parents.first() (git HEAD^1 linear walk)
- is_merge() = parents.len() > 1
- artifact_len() = total_bytes + sum(toc.len)

### Note (lib.rs:3520-3560 approx)
- pub struct Note { timestamp: i64, author: String, message: String }
- Deliberately OUTSIDE Version: folding timestamp in would break content-addressing (idempotent save)
- annotate(), note() accessor

### Received (lib.rs:3570-3590 approx)
- pub enum Received { FastForwarded, AlreadyHave, Diverged{ours,theirs}, Rejected }

### LogEntry (lib.rs:3595-3605 approx)
- pub struct LogEntry { version, parent: Option<String>, total_bytes, note: Option<Note> }

### Lorelake (lib.rs:3610+)
- pub struct Lorelake { chunk_size, chunks: ChunkStore, manifests, refs, notes, rows, edges, posting, counts, log }
- Clone is LOAD-BEARING: bedrock::sangdb::Versioned<Lorelake> pointer-swap-as-transaction pattern
- merge_from(fork) — fold fork into parent, LWW on key collision
- new(min, avg, max) -> Self
- commit(ref_name, data) — chunk, dedup, chain, advance ref
- commit_onto(ref_name, data, parents) — the primitive commit and merge are written in terms of
- commit_indexed(ref_name, data, indexes) — one artifact with co-located indexes
- commit_indexed_onto(ref_name, data, indexes, parents) — the TOC primitive
- append_indexed(ref_name, new_data, indexes) -> Option<String> — THE STREAMING LAW applied to indexes: O(|Δ|) append, earlier chunks carried forward BY HASH
- artifact(version_hash) -> Option<Vec<u8>> — full artifact: data + all TOC segments
- read_segment(version_hash, at) -> Option<&Vec<u8>>
- time_segments(version_hash, from, to) -> Vec<usize> — zone-map prune
- read_time_range(version_hash, from, to) -> Vec<&Vec<u8>> — pruned time-range read
- is_ancestor(ancestor, descendant) -> bool — BFS over all parents
- absorb(other) -> Vec<(String, Received)> — fold another lake into self (union)
- fork_ref(new_ref, from_version) -> bool — git branch <name> <commit>
- merge_base(a, b) -> Option<String> — BFS from b, then BFS from a; None = no shared history
- merge(ref_name, ours, theirs, data, note) -> String — caller computes the reconciled content; lorelake stores versions, it does not know what merging two documents means
- commit_with(ref_name, data, note) -> String
- commit_if_changed(ref_name, data, note) -> Option<String> — git commit declining empty commit
- annotate(version_hash, note)
- note(version_hash) -> Option<&Note>
- log(ref_name) -> Vec<LogEntry> — git log, first-parent only
- log_from(version_hash) -> Vec<LogEntry> — history from arbitrary version
- checkout(version_hash) -> Option<Vec<u8>>
- diff(from_hash, to_hash) -> Option<Diff> — exact chunk-level delta
- resolve_ref(ref_name) -> Option<String>
- list_refs() -> Vec<String>
- delete_ref(ref_name) -> bool — S3 DeleteObject; version manifest and chunks remain
- put_chunk(data) -> String
- has_all_chunks(hashes) -> bool
- register_version(ref_name, claimed_hash, version) -> bool — verify claimed hash matches content, advance ref if chunks present
- receive(ref_name, claimed_hash, version) -> Received — the git push rule: manifest always stored, ref only moves forward
- get_version(version_hash) -> Option<&Version>
- get_chunk_bytes(hash) -> Option<&Vec<u8>>
- has_chunk(hash) -> bool
- mark_backed(hash, dir)
- read_chunk_into(hash, buf) -> bool
- iter_hashes() -> impl Iterator<Item=&String>
- missing_chunks(hashes) -> MissingChunks
- get_inventory(version_hash) -> Option<PeerInventory>
- peer_fetch(version_hash, peer_base_url, peer_get, external_get) -> Result<()> — Mesh-LLM artifact transfer pattern

### Diff (lib.rs:3500-3515)
- pub struct Diff { added: Vec<String>, removed: Vec<String>, shared: usize }

### MissingChunks (lib.rs:3517-3523)
- pub struct MissingChunks { needed: Vec<String>, already_have: usize }

### PeerInventory (lib.rs:3485-3495)
- pub struct PeerInventory { version_hash: String, chunk_hashes: Vec<String>, total_bytes: usize }

### Lorelake tests (lib.rs:4380+)
- receiving_an_older_version_does_not_rewind_the_ref
- diverged() helper: two peers commit onto same base

## Omnigraph merge protocol (primary source: /home/ctown/projects/.agent-work/ref-omnigraph/docs/dev/merge.md, docs/user/branching/merge.md, docs/dev/writes.md, docs/dev/architecture.md, crates/omnigraph/src/ordered_cursor.rs, crates/omnigraph/src/exec/merge.rs)

### Four merge routes (per-table classifier)
1. No change: source contributes nothing
2. Pointer adoption: target == base, exact source table state becomes target's visible pointer
3. Proven insertion replay: complete retained source interval proves contiguous sequence of exact-ID, insertion-only transactions
4. General merge: compare base/source/target through proven lineage candidates or ordered full walk

### Seven conflict types (structured, never silently pick a winner)
- DivergentInsert
- DivergentUpdate
- DeleteVsUpdate
- OrphanEdge
- UniqueViolation
- CardinalityViolation
- ValueConstraintViolation

### Single-visibility-point CAS
- Every write: stage detached Lance commits, publish all pins in one __manifest CAS
- Merge: same publication boundary; pointer-only siblings ride the same manifest CAS
- Failure before CAS: target untouched, detached staging reclaimed by cleanup
- After CAS: merge complete, nothing follows publication
- MergeOutcome: AlreadyUpToDate | FastForward | Merged

### Ordered cursor (crates/omnigraph/src/ordered_cursor.rs)
- Two-phase id-ordered walk: narrow ordered scan sorts id+_rowid+_rowaddr only, then hydration in bounded chunks
- Hydration chunk: hard retained-byte ceiling, over-budget chunk dropped mid-stream and retried with half rows
- HYDRATION_CHUNK_TARGET_BYTES = KEYED_WRITE_MAX_BYTES = 32 MiB
- HYDRATION_CHUNK_HARD_BYTES = 2 * KEYED_WRITE_MAX_BYTES = 64 MiB
- KEYED_WRITE_MAX_ROWS = 8192, KEYED_WRITE_MAX_BYTES = 32 MiB
- HYDRATION_SCAN_BATCH_ROWS = 1024, HYDRATION_SCAN_BATCH_BYTES = 8 MiB
- Never sorts payload columns

### Proven insertion route
- omnigraph.insert_absence = "v1" transaction property
- Proven only when: one exact previous-version link and transaction UUID, insertion-only filtered Update over exactly physical id, no removed/updated fragments, complete nested schema/index-coverage metadata, physical-row totals matching manifest delta, exact source and target native branch incarnations under final gates
- History proof: 1024-version limit, follows read_version links
- No target MergeInsert join or target ID preflight
- FastForward with proven pure inserts into node types with no @unique/@range/@check/enum: validation skipped (proven_fast_forward_needs_no_validation)

### Cost model (merge.md table)
- Pointer adoption: metadata-only when no validation delta needed
- Proven insertion replay: walk K<=1024 transaction records, scan only certified source interval
- Adopt with delta: at least two full ordered scans (base and source)
- General three-way: at least three full ordered scans

### Merge publication
- Merge into named branch with physical effects: chain each merged table's chunks as detached commits on target's pin, publish one pin per table
- Merge onto main: pointer switch, main's registration takes source's pin, merge stages nothing
- Empty source delta: main keeps its own registration
- Pure-insert proof walks source's commit chain by read_version links from source pin to base pin
- Lineage candidate discovery compares base and side manifests by file identity, walks no chain

### Captured authority (writes.md)
- open_write_txn captures one immutable WriteTxn
- Finalization gate order: schema gate (shared permit) -> target branch -> touched (table identity, physical branch) entries in deterministic order -> coordinator publication
- A writer whose captured snapshot predates another publication loses the CAS and reprepares (ReadSetChanged)
- Every detached commit records omnigraph.staged_against_branch_incarnation and omnigraph.staged_against_graph_head
- Delete records omnigraph.deleted_ids (inline up to 64 KiB) or omnigraph.deleted_ids_path

### Branching model (docs/user/branching/merge.md)
- branch merge <source> --into <target> (--into defaults to main)
- GQ statement: branch merge "name" into main
- No commit precondition; no --delete-branch composition
- Merge preserves changes already integrated into a branch when merging back
- Source branch unchanged by merge; --delete-branch is optional separate step with own authorization
- Deleting a branch is irreversible, releases old history for later cleanup
- Conflict table: HTTP 409 for all conflict types
- Edges inserted on both sides: no declaration = both kept (multiset default); @unique(@src,@dst) = unique_violation; @key(@src,@dst) = converge if identical, divergent_insert if disagree
- merge_lineage session setting: on (default), verify (debug), off, request
- After large merge: run omnigraph optimize

### Merge classification mode
- merge_lineage = on: discovers candidates from Lance version metadata (fragment lists, deletion files)
- merge_lineage = verify: runs both classifiers, compares entity by entity, publishes scan's result, fails loudly on divergence (debug-build default)
- merge_lineage = off: forces full three-way scan everywhere (operational fallback)

## Song/PostingIndex.lean (proven semilattice)
- merge : List Nat → List Nat → List Nat — set union on strictly ascending lists
- merge_comm, merge_assoc, merge_idem: T1 semilattice laws PROVEN
- sa_merge: merge of SA lists is SA
- mem_merge: membership is set union
- sa_ext: uniqueness of sorted representation
- docs: index from (term, doc-id) pairs
- docs_append: T2 shard-then-merge = sequential build
- docs_perm: T2 order independence
- docs_mono: T8 appending never removes a doc
- mergeNoDedup: negative control (forgets to dedup, fails idempotence)

## Song/PostingQuery.lean (proven query correctness)
- inter: two-pointer intersection
- mem_inter: T9a exact set intersection
- andQ: AND query = fold of inter
- andQ_mem: T9b AND query returns exactly docs containing every term
- orQ: OR query = fold of merge
- orQ_mem: T9c OR query returns exactly docs containing some term
- andQ_shard: T10 shard soundness (doc-partitioned)

## sangdb ontology/conflicts.rs (CRDT safe cases)
- ConflictKind::ScalarValueDivergence
- detect_conflicts: find (entity, property) where two episodes assert different scalar values
- resolve_by_max: max over LinearOrder is a CRDT (merge_max_converges)
- Object/Array properties: set/accumulate merges already safe (merge_NB_converges/merge_BU_converges)
- Unsafe cases called out: bare LWW on scalar is NOT conflict-free (merge_B_order_matters counterexample)

## Rivet sangstore (primary source: /home/ctown/projects/rivet/.orchestration/REVIEW-sangstore.md, TASK-sangstore.md)
- SangStore driver: in-memory MVCC BTreeMap, WAL, compaction, checkpoint
- DatabaseDriver trait: create_txn, run, txn_retry_limit, checkpoint, shutdown
- TransactionDriver trait: atomic_op, get, get_key, get_range, get_ranges_keyvalues, set, clear, clear_range, commit, reset, cancel, add_conflict_range, get_estimated_range_size_bytes, approximate_size
- Snapshot isolation: reader pinned before a commit never sees it
- GC does not drop a version a live snapshot needs
- Conflict tracker: TransactionConflictTracker (shared code, not RocksDB's job)
- Version scheme: start_version from next_global_version() at txn creation, commit_version from same counter
- Known bugs fixed: snapshot stability, batch read-your-writes, atomic add 16 tasks 0 lost, WAL append mode, directory fsync after rename, reverse scan
- Lean model: prefix_is_committed, compaction_crash_window, snapshot_stable, gc_preserves_reads

## G4 S3 loop (placeholder numbers, box down)
- s3_loop.rs: publish, replicate, cold start, query_serve
- Wire format: chunks/<hash>, manifests/<hash> (TSV), refs/<name>
- PUBLISH: PUT chunks (If-None-Match: * or HEAD-then-PUT), PUT manifest, PUT ref LAST with If-Match ETag CAS
- REPLICATE: LIST manifests+refs, GET ref, GET missing manifests, walk parent chain, fetch missing chunks, RE-HASH (BLAKE3) verify
- COLD START: fetch only manifest + refs, lazy registration, serve read by fetching only needed chunks
- Numbers: ALL PLACEHOLDERS (box down)

## HelixDB (primary source: /home/ctown/projects/.agent-work/ref-helix)
- Rust on SlateDB (LSM on object storage)
- NO versioning or branching
- crates/db depends on AGPL helix-metrics: port ALGORITHMS only, never copy
- No RRF operator (fusion client-side)
- Apache-2.0 license

## Omnigraph (primary source: /home/ctown/projects/.agent-work/ref-omnigraph)
- v0.12.0 on unmodified Lance 11
- Vectors: IVF-Flat
- Traversal: in-memory CSR index
- MIT license
- Branching is Lance-bound: __manifest + Lance datasets
G2B1_REPORT.md read: 465 tests, 424 B/doc, p50 236us TOP_10, nDCG@10 0.479

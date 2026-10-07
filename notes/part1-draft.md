# PLANNER A — Part 1 of 10: What lorelake already guarantees

Operately document part: 1 of 10. Bound task: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Project: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Date: 2026-10-07. Evidence labels: REAL (re-read against primary source on 2026-10-07), PARTIAL, ABSENT, UNVERIFIED.

## 1. The existing layer (sangdb lib.rs, primary source read 2026-10-07)

**Version** (lib.rs:3365-3480 approx). pub struct Version { chunk_hashes: Vec<String>, parents: Vec<String>, total_bytes: usize, toc: Vec<IndexSegment> }. content_hash() feeds chunk_hashes, parents (no separator), toc — content-addressed at the version level. parent() -> Option<&String> = parents.first() (git HEAD^1 linear walk). is_merge() = parents.len() > 1. artifact_len() = total_bytes + sum(toc.len). [REAL]

**Note** (lib.rs:3520-3560 approx). pub struct Note { timestamp: i64, author: String, message: String }. Deliberately OUTSIDE Version: folding timestamp in would break content-addressing (idempotent save). annotate(), note() accessor. [REAL]

**Received** (lib.rs:3570-3590 approx). pub enum Received { FastForwarded, AlreadyHave, Diverged{ours,theirs}, Rejected }. [REAL]

**LogEntry** (lib.rs:3595-3605 approx). pub struct LogEntry { version, parent: Option<String>, total_bytes, note: Option<Note> }. [REAL]

**Lorelake** (lib.rs:3610+). pub struct Lorelake { chunk_size, chunks: ChunkStore, manifests, refs, notes, rows, edges, posting, counts, log }. Clone is LOAD-BEARING: bedrock::sangdb::Versioned<Lorelake> pointer-swap-as-transaction pattern. [REAL]

### 1.1 The versioning primitives (all REAL)

- commit(ref_name, data) — chunk, dedup, chain, advance ref. lib.rs:3693-3700.
- commit_onto(ref_name, data, parents) — the primitive commit and merge are written in terms of. lib.rs:3702-3705.
- commit_indexed(ref_name, data, indexes) — one artifact with co-located indexes. lib.rs:3710-3715.
- commit_indexed_onto(ref_name, data, indexes, parents) — the TOC primitive. lib.rs:3720-3745.
- append_indexed(ref_name, new_data, indexes) -> Option<String> — THE STREAMING LAW applied to indexes: O(|Δ|) append, earlier chunks carried forward BY HASH. lib.rs:3770-3800.
- artifact(version_hash) -> Option<Vec<u8>> — full artifact: data + all TOC segments. lib.rs:3810-3830.
- read_segment(version_hash, at) -> Option<&Vec<u8>>. lib.rs:3832-3836.
- time_segments(version_hash, from, to) -> Vec<usize> — zone-map prune. lib.rs:3845-3860.
- read_time_range(version_hash, from, to) -> Vec<&Vec<u8>> — pruned time-range read. lib.rs:3865-3875.
- is_ancestor(ancestor, descendant) -> bool — BFS over all parents. lib.rs:3880-3890.
- absorb(other) -> Vec<(String, Received)> — fold another lake into self (union). lib.rs:3900-3950.
- fork_ref(new_ref, from_version) -> bool — git branch <name> <commit>. lib.rs:3960-3970.
- merge_base(a, b) -> Option<String> — BFS from b, then BFS from a; None = no shared history. lib.rs:3975-3995.
- merge(ref_name, ours, theirs, data, note) -> String — caller computes the reconciled content; lorelake stores versions, it does not know what merging two documents means. lib.rs:4000-4020.
- commit_with(ref_name, data, note) -> String. lib.rs:4025-4035.
- commit_if_changed(ref_name, data, note) -> Option<String> — git commit declining empty commit. lib.rs:4040-4055.
- annotate(version_hash, note). lib.rs:4060-4065.
- note(version_hash) -> Option<&Note>. lib.rs:4067-4070.
- log(ref_name) -> Vec<LogEntry> — git log, first-parent only. lib.rs:4075-4085.
- log_from(version_hash) -> Vec<LogEntry> — history from arbitrary version. lib.rs:4090-4110.
- checkout(version_hash) -> Option<Vec<u8>>. lib.rs:4115-4130.
- diff(from_hash, to_hash) -> Option<Diff> — exact chunk-level delta. lib.rs:4135-4160.
- resolve_ref(ref_name) -> Option<String>. lib.rs:4165-4170.
- list_refs() -> Vec<String>. lib.rs:4175-4180.
- delete_ref(ref_name) -> bool — S3 DeleteObject; version manifest and chunks remain. lib.rs:4185-4195.
- put_chunk(data) -> String. lib.rs:4210-4215.
- has_all_chunks(hashes) -> bool. lib.rs:4220-4225.
- register_version(ref_name, claimed_hash, version) -> bool — verify claimed hash matches content, advance ref if chunks present. lib.rs:4230-4245.
- receive(ref_name, claimed_hash, version) -> Received — the git push rule: manifest always stored, ref only moves forward. lib.rs:4250-4280.
- get_version(version_hash) -> Option<&Version>. lib.rs:4285-4290.
- get_chunk_bytes(hash) -> Option<&Vec<u8>>. lib.rs:4295-4300.
- has_chunk(hash) -> bool. lib.rs:4305-4310.
- mark_backed(hash, dir). lib.rs:4315-4320.
- read_chunk_into(hash, buf) -> bool. lib.rs:4325-4330.
- iter_hashes() -> impl Iterator<Item=&String>. lib.rs:4335-4340.
- missing_chunks(hashes) -> MissingChunks. lib.rs:4345-4360.
- get_inventory(version_hash) -> Option<PeerInventory>. lib.rs:4365-4380.
- peer_fetch(version_hash, peer_base_url, peer_get, external_get) -> Result<()> — Mesh-LLM artifact transfer pattern. lib.rs:4385-4420.

### 1.2 The exact missing layer

The doc comment on merge() (lib.rs:4000-4020) states: "data is the reconciled content, which the caller computes: lorelake stores versions, it does not know what merging two documents means."

This is the precise gap. Lorelake gives us:
- Content-addressed versions with parent links (REAL)
- Branch refs with fast-forward only semantics (REAL)
- merge_base via BFS (REAL)
- A merge() that records a two-parent commit given caller-supplied bytes (REAL)
- Divergence detection via receive() -> Received::Diverged (REAL)

What it does NOT give us:
- A typed row-level merge algorithm (ABSENT — caller supplies opaque bytes)
- A route classifier (no-change / pointer adoption / insertion replay / general) (ABSENT)
- A conflict taxonomy (ABSENT — no structured conflict types)
- Single-CAS atomic publish (PARTIAL — code in g4 worktree; numbers pending)
- as_of(timestamp) time travel (PARTIAL — checkout by hash; no timestamp index)
- Git compatibility (ABSENT — BLAKE3, not git objects)
- CRDT types and op-log (PARTIAL — max-CRDT only in ontology/conflicts.rs; gossip is opaque bytes)

The staging plan in the matrix document (B7oxsbIuVr37WjLWEze2mb, stage 4-6) names the missing pieces: typed three-way row merge on merge_base (port Omnigraph route classifier + 7 conflict types), as_of(timestamp), git bridge, CRDT library.

## 2. What Omnigraph adds that we port (primary source: ref-omnigraph/docs/dev/merge.md, read 2026-10-07)

Omnigraph's merge protocol adds four things lorelake lacks:

1. **Per-table route classifier** (merge.md "Per-table decision"): For every table lifetime, merge compares base/source/target and chooses one of four routes: no-change / pointer adoption / proven insertion replay / general ordered cursor. [REAL — read from source]

2. **Seven typed conflict kinds** (merge.md "Conflicts"): DivergentInsert, DivergentUpdate, DeleteVsUpdate, OrphanEdge, UniqueViolation, CardinalityViolation, ValueConstraintViolation. Conflict detection never silently picks a winner. [REAL — read from source]

3. **Single-visibility-point CAS** (writes.md "The protocol"): Every write stages detached Lance commits, publishes all pins in one __manifest CAS. Failure before CAS leaves target untouched. After CAS, merge complete. [REAL — read from source]

4. **Ordered cursor for general merges** (ordered_cursor.rs): Two-phase id-ordered walk that never sorts payload columns. Narrow ordered scan sorts id+_rowid+_rowaddr only, then hydration in bounded chunks with hard retained-byte ceiling (64 MiB), over-budget chunk dropped mid-stream and retried with half rows. [REAL — read from source]

## 3. The port target: what replaces Lance

Omnigraph's branching is Lance-bound (__manifest + Lance datasets). Our port target is lorelake chunks/manifests. The mapping:

| Omnigraph concept | Lorelake replacement | Evidence |
|---|---|---|
| __manifest (Lance dataset) | refs/<name> -> version_hash + manifests/<hash> | lib.rs:3550, 3693 |
| Table (Lance dataset) | One ref per face (rows, edges, posting, counts, vector) | lib.rs:3610 |
| Detached commit (staged) | New version with parent = current ref head, not yet published | lib.rs:3720 |
| Manifest CAS | S3 If-Match on refs/<name> ETag | g4-s3-loop/src/s3_loop.rs:931 |
| Ordered cursor | Chunk-level ordered scan over sorted row keys | lib.rs:4110 |
| Proven insertion replay | commit_if_changed + content-addressed dedup | lib.rs:4040 |
| Pointer adoption | ref points at existing version hash (zero-copy) | lib.rs:3960 |
| General three-way merge | merge_base + typed row merge (Part 2 of this plan) | lib.rs:3975 |

## 4. What does NOT port

The following Omnigraph mechanisms are Lance-specific and do NOT port:

1. **Fragment lineage tricks** (merge_lineage session setting, fragment lists, deletion files). These discover merge candidates from Lance version metadata. Our replacement: content-addressed chunk manifests give us the same information natively — diff(from_hash, to_hash) at lib.rs:4135 is the exact chunk-level delta, no heuristics.

2. **Lance MergeInsert join** (keyed update adapter). Our replacement: row-level merge via hashtrinity Table faces (Part 2).

3. **Lance spill context** (150 MiB memory pool, 100 GiB scratch quota). Our replacement: bounded hydration chunks in the ordered cursor equivalent (Part 2 general route).

4. **Lance native refs** (branch_control, incarnation-suffixed refs). Our replacement: lorelake refs are already content-addressed strings; no separate ref layer needed.

## 5. Consolidation interplay (Part 8 preview)

The single iotaDB repo (consolidate-and-rename project facts) will host:
- engine/ite — row face (was sangdb/src/{bom,client,codebook,cube,*face*.rs})
- engine/snow — column+posting+vector+edge faces (was sangdb/src/{gossip,lsh,otlp,partition,prisma,raw_sync,shuffle,sqlexec,sqlite,vector}.rs)
- engine/postgres — wire protocol (was sangdb-core/src/{crud,http,resp,s3}.rs)
- engine/rocks — storage substrate, the Iotalake type (was bedrock::sangdb::Lorelake)
- lake/ — iotalake_server binary
- auth/kleis/ — identity and credentials

The versioning and replication plane lives in engine/rocks (the Iotalake type and its merge/as_of/CRDT extensions) + lake/ (the S3 loop that publishes it). The 8 diverged files between sangdb and sangdb-core (lib.rs, vector.rs, client.rs, gossip.rs, mqtt.rs, resp.rs, shuffle.rs, workflow/engine.rs) are reconciled per the B.2 per-file decisions; the versioning plane adds new files, does not modify the 8.

## 6. Negative control for Part 1

Claim: "lorelake does not know what merging means." Negative control: a test that calls Lorelake::merge() with two branches that both modified the same row, and asserts the result is a two-parent commit with caller-supplied bytes (NOT a typed merge). If a future implementation silently changes merge() to do typed row merge, this test goes RED (the caller-supplied bytes would be rejected or transformed). [The test is specified here; it is NOT yet written — this is a plan, not code.]

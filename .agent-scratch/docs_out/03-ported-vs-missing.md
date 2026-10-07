# What memoryfold / intent / sangdb ontology already port (and what is genuinely missing)

This is the inventory the brief asks for. Every claim carries `path:line` and is labelled **REAL** (closed-form code + a test or doc), **PARTIAL** (one face wired, the rest not), **ABSENT** (no code or doc claims to do it), or **UNVERIFIED** (the substrate exists, no caller has measured it).

Reads are from: `memoryfold` at `main` HEAD on 2026-10-07 (the same tree the w47-landscape / w49-work / w1-memoryfold-doctree worktrees track); `intent-core::memory` at the working tree's `main`; `sangdb/src/ontology` at `main`.

## 1. mem0-style write operations

memoryfold ports the closed-form 2×2 table that decides ADD / UPDATE / DELETE / NOOP **without a model call**. The closed form is the O(1) isomorph of mem0's LLM update phase — the brief calls it the mem0 update target.

| Operation | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| ADD (new fact, appended) | REAL | `MemoryOp::Add` at `memoryfold/src/lib.rs:50`; `MemoryStore::ingest` returns it at `:911` |
| UPDATE (later-session assertion supersedes an earlier) | REAL | `MemoryOp::Supersede { supersedes: usize }` at `memoryfold/src/lib.rs:53`; the prior record is retained (tombstone), `superseded_by` map at `:906`; the `superseded_searchable` flag at `lib.rs:73` toggles soft-vs-hard hide, matching mem0 UPDATE semantics |
| DELETE (revocation) | REAL | `MemoryStore::retract` at `memoryfold/src/lib.rs:927`; postings contribution removed, slot stays as tombstone so ids remain stable; a test asserts search results equal the pre-add store (the doc comment at `lib.rs:925`) |
| NOOP (duplicate) | REAL | `MemoryOp::Noop { duplicate_of: usize }` at `lib.rs:51`; 2×2 table on entity Jaccard × token Jaccard at `lib.rs:885` |
| LLM-driven dedup / merge | ABSENT | `MemOpsPolicy` is a closed-form table, not an LLM call. The brief asked: "the dedup-only arm disables update" — `MemOpsPolicy { allow_supersede: false, .. }` at `lib.rs:82` is that arm |

Also in intent:

| Operation | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| ADD | REAL | `MemoryStore::add` at `intent-core/src/memory/store.rs:136`; `class` and `origin` derived from `WritePath` at `:387`, never caller-supplied |
| UPDATE (supersede) | REAL | `MemoryStore::supersede` at `intent-core/src/memory/store.rs:200`; refuses an agent-supersede of an operator record (`:217`, `refuse_agent_on_operator`); the prior record is kept and `MemoryStatus::Superseded` is recorded |
| DELETE (retract) | REAL | `MemoryStore::retract` at `intent-core/src/memory/store.rs:245`; produces a `MemoryStatus::Retracted` record, never a hard delete |
| NOOP (automatic) | ABSENT | No automatic LLM "this is a duplicate" pass; the dedup gate is the `is_content_hash` body hash |
| Provenance gate | REAL | `add` at `intent-core/src/memory/store.rs:144` refuses an empty `receipt_id`; `add_skill` at `:180` checks the content hash via `verify_baseline` |

What is **genuinely missing** in the closed-form write policy:
- The 2×2 table does not distinguish *update* from *re-statement* from *refinement*; it emits `supersede` whenever entity Jaccard ≥ `entity_same` and lexical Jaccard sits in the (new, dup) band and `record.session > old.session`. A fact-restating-an-earlier-fact with new evidence is the same op as a fact-replacing-an-older-fact. mem0's LLM classifier would distinguish those.
- Session-coarseness: `record.session` is a `usize` conversation coordinate. A real session id (`session:<id>`) lives only in `intent-core::Scope`; the two are not interchangeable.
- No `invalid_at` per record. Superseded records stay forever; a sweep that drops superseded-after-N-sessions would need its own gate.

## 2. Zep / Graphiti-style temporal validity

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| `valid_at` (event time) on a memory fact | ABSENT in memoryfold | The `temporal` field on `Hit` at `memoryfold/src/lib.rs:215` is a *session-distance decay* `(-d/8).exp()` at `lib.rs:1059`, not event time. `MemoryRecord` has no `valid_at` |
| `valid_at` on a **tuple** | REAL in sangdb ontology | `Tuple.valid_from: i64` at `sangdb/src/ontology/relationships.rs:24` |
| `invalid_at` on a tuple | REAL in sangdb ontology | `Tuple.invalid_at: Option<i64>` at `sangdb/src/ontology/relationships.rs:26`; doc at `:18`: "Invalidation rather than deletion: a fact that was believed and then superseded is part of the record" |
| `holds_at(when)` | REAL in sangdb ontology | `Tuple::holds_at` at `sangdb/src/ontology/relationships.rs:41` |
| `expired_at` (when it was marked invalid) | ABSENT in all three | None of memoryfold, intent-core::memory, or sangdb ontology store a separate "marked at" stamp distinct from `invalid_at` |
| Bi-temporal (valid AND transaction time, separately queryable) | ABSENT in memoryfold, PARTIAL in sangdb ontology | SangDB has `holds_at(when)` on valid time, but no transaction-time query. memoryfold has nothing at all |
| Saga / summarization with separate wall-clock and episode-time watermarks | ABSENT in memoryfold | The w49-work tree does NOT have `SagaNode`; `summarize_saga` lives in Graphiti (`graphiti_core/graphiti.py:499`), not here |

What is genuinely missing:
- An `as_of(t)` query that returns the memory-fact set valid at `t`. memoryfold has no valid-time concept on memory records (only on tuples, and tuples live in sangdb ontology, not memory).
- A `last_summarized_at` watermark. Graphiti carries two: wall-clock (`last_summarized_at`) for the *next-run filter*, and episode-time (`last_summarized_episode_valid_at`) for the *public temporal* (`graphiti_core/nodes.py:872`–`:876`). Neither exists here.

## 3. Letta-style pinned core memory

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| In-context blocks (persona, human, …) | ABSENT in memoryfold and intent-core::memory | Letta ships `persona.mdx`, `human.mdx`, `project.mdx`, `memory_filesystem.mdx` as defaults (`letta-code/src/agent/prompts/`); we have nothing |
| Memory filesystem (MemFS) backed by a git projection | ABSENT in memoryfold, intent-core::memory, and sangdb ontology | Letta's `MEMORY_DIR` is a git-backed filesystem (`letta.md:46`) with `git commit` per turn; the primary agent recompiles on the next turn |
| `persona` and `human` are read-only labels | ABSENT | `READ_ONLY_BLOCK_LABELS = ["memory_filesystem"]` at `letta-code/src/agent/memory-constants.ts:1` — only one of three blocks is read-only in the new layout, after LET-7353 dropped the skills block |
| Byte-budget assembly under `/doctor` | ABSENT | `letta.md:33` says the harness flags the system prompt when it grows too large; we have nothing |

What is genuinely missing:
- A `persona` block, a `human` block, a `project` block, and a `memory_filesystem` block.
- A MemFS git-backed projection. Memoryfold's `memoryfold::checkpoint` is a *git history* feature (`memoryfold/docs/git-agent-history.md`) — it projects session metadata to refs, not block contents to a worktree.
- The `MemCube` typed-boundary concept *is* here (`memoryfold/src/memos.rs:83`), but the cube's `MemCubeConfig` is a flat config struct, not a multi-block assembly with a per-block label.

## 4. mem0 / Graphiti-style episode provenance

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| `source_id` on each record (turn coordinate) | REAL | `MemoryRecord.source_id: Option<String>` at `memoryfold/src/lib.rs:104`; LoCoMo `D3:14` shape is what the loader writes; the `Hit` carries it through search at `w49-work/src/lib.rs:263` (`Hit.source_id: Option<String>`) |
| Raw lossless payload (verbatim text) | REAL | `MemoryRecord.raw_payload: Option<String>` at `memoryfold/src/lib.rs:113`; `from_text_with_raw` at `:147`; the `Hit` returns either the lift or the raw depending on the score margin (PageIndex high-precision mode, `memoryfold/src/lib.rs:110`) |
| Episode-to-fact graph lineage | PARTIAL | SangDB has `OntologyEvent::RowChanged` with `previous` and `at` (`sangdb/src/ontology/store/mod.rs:167`); memoryfold has a `source_id` string but no dedicated `Episode` struct; intent has `Evidence` at `intent-core/src/memory/record.rs:39` and `Scope::Session`, but `Evidence` is a content reference (file path + content hash), not a turn coordinate |
| Verbatim quote byte-identical to source | REAL on memoryfold w49-work | `citation::verify` at `w49-work/src/citation.rs` is byte-for-byte equality; no fuzzy substring; the citation carries `byte_range`, `page_range`, `heading_path`, `quote_sha` (`w49-work/docs/citation-contract.md`) |

What is genuinely missing:
- A typed `Episode` struct with `id`, `group_id`, `created_at`, `valid_at`, `source_description`, `name`, `body`. Graphiti's `EpisodicNode` at `graphiti_core/nodes.py:318` is the model.
- A `NEXT_EPISODE` edge in our graph store. Graphiti forms per-group episode chains (`graphiti_core/edges.py:822`).
- A typed link from `EpisodicNode → EntityEdge` (a fact asserts where from) that is not just a string column.

## 5. Letta-style reflection / sleep-time

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| Background reflection subagent | ABSENT in memoryfold and intent-core | Letta runs `letta-code/src/agent/subagents/builtin/reflection.md` between turns; reads transcript, edits memory blocks, creates skills, reports a `git commit` per turn |
| Compaction (summarize old context into a block) | ABSENT | `SleeptimeSelector.tsx` at `letta-code/src/cli/components/SleeptimeSelector.tsx:1` is a UI; the engine is the Letta server, not visible in OSS |
| Memory hygiene measurement (stale ratio) | REAL in intent-core | `MemoryHygiene` at `intent-core/src/memory/hygiene.rs:33`; `STALE_RATIO_BOUND_PERMILLE` exported from `mod.rs:36` |
| Curation at compaction (the W10 mechanism) | ABSENT | The bound is measured, not enforced |

What is genuinely missing:
- A nightly / on-trigger job that reads N episodes, summarises, and writes back a single consolidated `SagaNode`-style record (the Graphiti `summarize_saga` shape).
- A reflection subagent that reads its own recent transcripts, decides what to remember, and commits a content-addressed memory write.

## 6. Graphiti-style communities (cluster entities into themes)

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| Label-propagation community detection | ABSENT | `graphiti_core/utils/maintenance/community_operations.py:95`; not ported |
| `CommunityNode` and `CommunityEdge` types | ABSENT | `graphiti_core/nodes.py:687`, `graphiti_core/edges.py:575`; not ported |

## 7. Retrieval (semantic, BM25, graph, rerank)

| Concept | REAL / PARTIAL / ABSENT | Evidence |
|---|---|---|
| BM25 with named `k1` and `b` | REAL | `bm25_k1 = 1.2`, `bm25_b = 0.75` at `memoryfold/src/lib.rs:347`; `with_bm25` builder at `:305` |
| Fused 4-signal retrieval | REAL | `FusionModel` at `memoryfold/src/lib.rs:273`; `hybrid_control()` weights at `:254` (lex 0.45, sem 0.25, ent 0.20, temp 0.10) |
| Survey-then-expand (pyramid + DocTree) | REAL on w49-work | `PyramidStore` at `memoryfold/src/pyramid.rs:121`; `DocTree::from_structure` at `w49-work/src/doctree.rs:480` (added on the w49-work branch); `landscape_tree.rs` is the repo-card tree |
| Real dense semantic arm (a real embedding model) | ABSENT | The current "semantic" arm is a 64-slot hashed-cosine feature at `memoryfold/src/lib.rs:1267`; RRF with that arm scored 0.626 vs lexical 0.850 on LongMemEval-S (`memoryfold/RESULTS.md`) — measured, not guessed |
| Graph traversal in fusion | ABSENT in memoryfold | SangDB has `RelGraph::check` at `sangdb/src/lib.rs:8487` (Zanzibar reachability); memoryfold has no k-hop expansion |
| Cross-encoder reranker | ABSENT | No `CrossEncoder` client wired into the fusion head |
| Real graph-backed RAG (entities → edges → facts) | ABSENT | memoryfold is row-store + BM25 + entity Jaccard, not a graph |

What is genuinely missing:
- A real dense embedding arm in memoryfold. The SpecX "Embedding plane: one embedding server for ingest, search, memory and agents" project at Operately `embedding-plane-one-for-ELFfa0hSEGfWQdrC71whbc` is the planned home, but the server does not exist (Operately doc `6pEAFqjOs1SyH6l83ajX5` U-2 says: "the embedding model has no named candidate and no measured recall").
- A graph expansion step in the fusion. Today `RelGraph::check` is a transitive-closure answer; there is no k-hop retrieval that fuses the answer with BM25 hits.

## 9. intent-specific gaps (the SPEC-M row by row)

SPEC-M (`D2Dw2H0RIzcuxLLM984VD`) is the existing index spec; it names 45 requirements across BM25 / semantic / ontological claims / tree query / SQL. The "missing" list above subsumes SPEC-M's missing list. Cross-references:

- BM25 in intent (R-08/09/12): ABSENT; intent SQL index is `LIKE '%needle%'`. Home: memoryfold.
- Semantic arm in intent (R-13 to R-17): ABSENT; intent has no vector store. Home: sangdb vector face.
- As-of query on memory (R-18/21): ABSENT; `effective` folds to now only.
- Claims with the seven-part tuple (R-22): PARTIAL on sangdb ontology `Tuple` (5 of 7 parts); ABSENT on intent memory.
- Tree arm (R-29 to R-35): REAL on memoryfold's `landscape_tree`; intent side ABSENT.
- SQL surface (R-36 to R-41): REAL on sangdb's Postgres wire (`sangdb/src/resp.rs:1059` `pg_serve`); intent SQL over it is ABSENT.

## 10. What we have *more* than they do

- **A typed `MemCube` boundary with PII redaction and trust-and-safety screening before write.** `MemCube::add` at `memoryfold/src/memos.rs:140` runs `screen::probe` then `pii.redact` then `MemoryStore::ingest`. None of Graphiti, Zep, mem0, Letta does this on the write path; mem0 has metadata filtering, Letta has memory-format constraints.
- **A citation primitive that is byte-identical to source, not fuzzy.** `w49-work/src/citation.rs` and `w49-work/docs/citation-contract.md`: "It is not a similarity score; there is no threshold and no tolerance."
- **A pyramid store that produces a coarse-to-fine survey view.** `pyramid.rs` (`Pyramid`, `PyramidStore`, `survey`) is real. None of the four vendor systems has an explicit term-level pyramid.
- **A write path with provenance derived from a closed set, never caller-supplied.** `intent-core::memory::record.rs` WritePath derivation (`MemoryClass` derived from `WritePath`, not from `NewMemory`).

The matrix tells you what is in each column. This document tells you which cells on our side are wired, which are partly wired, and which need a unit of work. The ranked improvements are the next document.
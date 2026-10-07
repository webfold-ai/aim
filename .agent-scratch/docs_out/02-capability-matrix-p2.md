# Capability matrix: Graphiti, Zep, mem0, Letta vs memoryfold, intent, sangdb ontology store — part 2 of 2

Companion to doc id `01-capability-matrix` (sections 1–5). Same cells, same labels. This part covers consolidation / sleep-time / reflection (6), pinned core memory (7), provenance (8), multi-session scope (9), multi-tenancy (10), latency and cost (11), storage backends (12), and the headline.

## 6. Consolidation / sleep-time / reflection

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Background consolidator (job that reads many episodes, produces fewer facts) | REAL — `Graphiti.summarize_saga` at `graphiti_core/graphiti.py:499`; builds/updates a `SagaNode.summary` with a wall-clock watermark and a separate episode-time watermark (the `last_summarized_at` vs `last_summarized_episode_valid_at` distinction at `nodes.py:872`–`:876`) | UNVERIFIED — managed | REAL — mem0 docs claim the run-time distillation is "ADD-only"; a separate temporal reasoning pass extracts event time / ongoing / completed (docs/core-concepts/memory-evaluation.mdx:48) | REAL — `letta-code/src/agent/subagents/builtin/reflection.md` is a *reflection subagent* that runs in the background between turns; reads transcripts, edits memory blocks, creates skills; commits via `git` to a MemFS-backed memory | ABSENT — `pyramid.rs` holds per-record `Pyramid` (first-N-terms summaries) but no nightly consolidation loop; `audit/quadrant.rs` measures hygiene, does not reduce | ABSENT — `MemoryHygiene::hygiene` at `intent-core/src/memory/hygiene.rs:33` measures the stale ratio, does not reduce | ABSENT — no background loop |
| Community detection (cluster entities into themes) | REAL — `graphiti_core/utils/maintenance/community_operations.py:85` `label_propagation` produces `CommunityNode`s; `Graphiti.build_communities` at `graphiti.py:1608` | UNVERIFIED — managed | ABSENT — no community detection in OSS | ABSENT | ABSENT | ABSENT | ABSENT |
| Episodic memory category (events with a date) | REAL — `EpisodicNode` at `nodes.py:318` carries `valid_at`, `source_description` and a `NEXT_EPISODE` edge at `edges.py:822` | UNVERIFIED — managed | PARTIAL — `MemoryType.EPISODIC = "episodic_memory"` is in the enum at `mem0/configs/enums.py:4` but the OSS path does not treat it specially | ABSENT | ABSENT — `MemoryRecord.session` is the closest analogue, and it's a turn coordinate, not an event time | ABSENT | ABSENT |
| Procedural memory (skills / recipes) | ABSENT — not modelled | UNVERIFIED — managed | PARTIAL — `MemoryType.PROCEDURAL = "procedural_memory"` enum at `mem0/configs/enums.py:6`; `_create_procedural_memory` at `mem0/memory/main.py:2043` | REAL — `MemoryKind::Skill` in `letta-code/src/agent/memory.ts:33`; `reflection.md` explicitly distinguishes *memory edits* from *skill generation* | ABSENT — `MemoryKind::Skill` exists in intent but not in memoryfold; `MemCubeConfig` is the closest home (`memoryfold/src/memos.rs:33`) | REAL — `MemoryKind::Skill` at `intent-core/src/memory/record.rs:54`; `add_skill` at `intent-core/src/memory/store.rs:180`; `verify_baseline` at `intent-core/src/memory/store.rs:408` checks the content hash before write | ABSENT |

## 7. Pinned core memory

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| In-context pinned blocks (always-on persona / user / project) | ABSENT | UNVERIFIED — managed | ABSENT | REAL — `letta-code/src/agent/memory.ts:31` `MEMORY_BLOCK_LABELS = ["persona", "human"]` (the README calls this *core memory*); `letta.md:31` doc says "Editable segments of the system prompt"; `persona.mdx` and `human.mdx` ship as defaults; `project.mdx` is also a default label | ABSENT | ABSENT — intent's pinned blocks are not a thing; the `memory` tool returns ranked hits | ABSENT |
| Byte-budget assembly of pinned blocks | UNVERIFIED | UNVERIFIED — managed | UNVERIFIED | REAL — `letta.md:33` doc says "harness flags your system prompt for `/doctor` when it grows too large"; also `memory-format.test.ts` exists. A pinned-block budget is a stated rule, not measured by me | UNVERIFIED — Pyramid is per-record term level | ABSENT | ABSENT |

## 8. Provenance

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Episode-to-fact lineage (which episode asserted which fact) | REAL — `EntityEdge.episodes: list[str]` at `edges.py:267`; `EpisodicNode` carries `source_description` and `valid_at` | UNVERIFIED — managed | PARTIAL — `linked_memory_ids` at `mem0/memory/main.py:644` is a memory-to-memory link, not an episode-to-memory link | ABSENT — no episode-to-fact wiring in `letta-code` | PARTIAL — `MemoryRecord.source_id: Option<String>` at `memoryfold/src/lib.rs:104`; `raw_payload` for the verbatim text; **no dedicated episode struct** | PARTIAL — `MemoryRecord` carries `scope` (`session:<id>`) and `Evidence`, but `Evidence` is a content reference (file path + content_hash), not a conversation turn coordinate | REAL — `OntologyEvent::RowChanged` at `sangdb/src/ontology/store/mod.rs:167` records `previous` and `at` for every row change |
| Source-to-fact weighting | REAL — `Tuple.weight: f64` at `relationships.rs:37` (in SangDB) and `Tuple.context` at `:30`; in Graphiti, `EntityEdge.attributes: dict` at `edges.py:289` | UNVERIFIED — managed | REAL — `how-it-works.mdx:48` temporal reasoning pass records precision and memory type per fact | ABSENT | ABSENT | ABSENT — `Evidence::kind` distinguishes file / run / session / message etc. at `intent-core/src/memory/record.rs:39` | REAL — `Tuple.weight` (default `1.0` per `relationships.rs:30`) and `Tuple.context` |
| Trust-weighted read | REAL — `provenance::source_weights` and the semiring-homomorphism confidence function are named in the SangDB ontology doc comment at `sangdb/src/ontology/mod.rs:13` | UNVERIFIED — managed | UNVERIFIED | UNVERIFIED | ABSENT | ABSENT | PARTIAL — the weight exists; a confidence function over it is not in this read |

## 9. Multi-session scope

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Sessions as a first-class coordinate | REAL — `EpisodicNode` has a session and `NEXT_EPISODE` edges at `edges.py:822` form a per-group chain | UNVERIFIED — managed | REAL — `mem0.add` accepts `user_id`, `agent_id`, `run_id` (`mem0/main.py:771`–`:774`); sessions are scoped by these IDs | REAL — `letta-code/src/agent/prompts/letta.md:8` doc: "All of your experience (message history) is stored in *recall memory* automatically"; concurrent `conversation_id`s share `agent_id` (`letta.md:10`) | REAL — `MemoryRecord.session: usize` at `lib.rs:97`, `BenchmarkCase.question_session: usize` at `:194` | REAL — `Scope::Session(session: String)` at `intent-core/src/memory/record.rs:88`, the `memory` tool defaults a session-scoped write to the caller's session (`intent-agent/src/tools/memory.rs:135`) | REAL — episode ontology at `sangdb/src/ontology/agent_sessions.rs:176` (`agent_sessions_ontology`); `Episodic` is an object type |
| Cross-session retrieval (a query over all of a user's sessions) | REAL — `Graphiti.search` is group-scoped (`graphiti.py:1653`) | UNVERIFIED — managed | REAL — `mem0.search` with `filters={"user_id": "..."}` (`mem0/main.py:416`) | REAL — recall subagent searches across all of an agent's messages | REAL — `MemoryStore::search` is store-scoped, no user/session filter | REAL — `MemoryIndex::search` with a `MemoryIndexError::EmptyNeedle` etc. (`intent-core/src/memory/index.rs:27`) | REAL — `sangdb::ontology` is group-scoped via `namespace_graph` at `sangdb/src/ontology/codebase_memory.rs:64` |
| Group / tenant isolation | REAL — `group_id: str` is a parameter on `add_episode` (`graphiti.py:1101`) | UNVERIFIED — managed | REAL — `user_id` / `agent_id` / `run_id` (above) | ABSENT — agent-level, no tenant | ABSENT | REAL — `Scope::Project(String)` and `Scope::Global` at `intent-core/src/memory/record.rs:88` | REAL — `Lorelake` is a single store, namespaces are folder conventions |

## 10. Multi-tenancy

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Per-tenant ACL (a real `check` on every read) | REAL — `@handle_multiple_group_ids` at `graphiti_core/decorators.py` validates `group_id`; rows are scoped by `group_id` | UNVERIFIED — managed | PARTIAL — `users.check_membership` is not in OSS, but Platform has multi-tenant isolation | ABSENT | ABSENT | PARTIAL — `DenyOperatorMemory` at `intent-agent/src/tools/memory.rs:270` denies agent-promotes-to-operator; `MemCube::can_read` at `memoryfold/src/memos.rs:123` is the closest | REAL — `RelGraph::relate`/`check` (`sangdb/src/lib.rs:8408`) and `Relationships::check`; SpiceDB-style tenants |
| Hard tenant separation (separate storage) | ABSENT — Graphiti stores all groups in one Neo4j | UNVERIFIED — managed | UNVERIFIED — mem0 Platform is multi-tenant, OSS is single-tenant | UNVERIFIED — letta is single-tenant by default | ABSENT — single store | ABSENT — single store | PARTIAL — one store, namespaces per folder |

## 11. Latency and cost

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Median query latency | REAL — "typically sub-second" per `graphiti/README.md:128` (CLAIMED, not measured by me) | CLAIMED — "sub-200ms performance at scale" per `graphiti/README.md:103` (CLAIMED, vendor) | CLAIMED — mem0 README table: p50 0.88s LoCoMo, 1.09s LongMemEval (vendor CLAIMED) | UNVERIFIED | REAL — `RESULTS.md`: lex-only 28.9 µs on LongMemEval-S, 8.06 µs on LoCoMo (measured) | ABSENT — no measured query latency | UNVERIFIED |
| Token budget per query | UNVERIFIED | UNVERIFIED | CLAIMED — 6,956 mean tokens on LoCoMo, 6,787 on LongMemEval (`memory-evaluation.mdx:73`–`:90`) (vendor CLAIMED, ±1 pt CI) | UNVERIFIED | UNVERIFIED | UNVERIFIED |

## 12. Storage backends

| Capability | Graphiti | Zep (managed) | mem0 OSS | Letta | memoryfold | intent-core | sangdb ontology |
|---|---|---|---|---|---|---|---|
| Pluggable backend | REAL — Neo4j / FalkorDB / Kuzu / Neptune at `graphiti_core/driver/__init__.py` | UNVERIFIED — managed | REAL — Qdrant, Weaviate, Pinecone, pgvector, etc. via `mem0/vector_stores/` | UNVERIFIED — server-side | ABSENT — `hashtrinity::Table` is the only backend | ABSENT — JSONL files at `~/.local/share/memoryfold/store.jsonl` after PR 3; the SQLite derived index is in-memory per query (SPEC-M N-4) | REAL — `Lorelake` is the storage type; `OntologyStore` is an alias at `sangdb/src/ontology/store/mod.rs:406`; one set of chunk / row / edge / posting / counts / log faces |
| S3-backed / object-store-backed | UNVERIFIED | UNVERIFIED | UNVERIFIED | UNVERIFIED | ABSENT | ABSENT | PARTIAL — chunk-store/`vocations` exists in `Lorelake` but the lorelake S3 gateway work is `sangdb-core` PR 2 and numbers are pending (Operately doc `B7oxsbIuVr37WjLWEze2mb`) |

## The headline

- **Graphiti** is the only system with first-class *bi-temporal validity on entity edges* and a real *episode-to-fact graph lineage*; ours has `valid_at` for **tuples** in the ontology store but **not for facts** in memoryfold or intent. The rest of us have one of: ingestion-time only, or session-coordinate only.
- **mem0** has the cleanest write operation model (ADD-only with linking) and the deepest published numbers — but the OSS path has no real graph and the numbers are vendor-claimed.
- **Letta** has the only *pinned core-memory* concept and a *reflection / sleep-time* subagent — but no entity graph and no temporal validity.
- **Zep** is the managed service; the OSS repos only show the eval harness.
- **memoryfold** has the deterministic write op (mem0 ADD/UPDATE/DELETE/NOOP equivalent) and the BM25 + 4-signal fusion, **but no dense semantic arm**, **no episode provenance** beyond `source_id`, and **no bi-temporal validity** on the memory face.
- **intent-core::memory** has provenance (scope + evidence + receipt) and the cleanest write path (WritePath-derived `class` and `origin`), **but no temporal validity at all** and **no semantic arm**.
- **sangdb ontology** has the tuple-level bi-temporal validity (`Tuple.invalid_at`) and the Zanzibar `RelGraph`, **but the inference face is "to-be-built"** — every cell with `UNVERIFIED` above is "the substrate is here, no LLM extractor wired yet."

The four published vendor systems give us a clear shopping list; the matrix below is what is ported and what is not. That is the next document.
# How the agent-memory improvements connect to the session-ingest pipeline and the OpenCode-DB-to-dataset goal

The brief says the owner rule is "traces become a dataset, the dataset becomes memories, lessons and graph before anything is deleted" and the standing rule is "do NOT delete or move the OpenCode database (~/.local/share/opencode) until traces have been converted to a dataset and the dataset into memories, lessons and graph, and that is verified." This document sketches the pipeline and where each ranked improvement slots in.

I read primary sources from four places:

- `opsfold/src/session_episodes` at `/home/ctown/orca/workspaces/fold/jev-serve/opsfold/src/session_episodes/{episode,transcript,trace}.rs` — the in-flight trace-to-episode pipeline.
- The Operately document `DWtyQVkUmWcPW323DR7H4k` (memoryfold persistence defects, 2026-10-07) which states: "Session ingest (Claude Code, Codex, OpenCode, Pi) into dataset, memories, lessons and graph. ONE reader layer: modelfold auto::transcript/episode (worker session-readers, run_9ba264bf40f7) emits Episodes with byte range + sha256; worker session-ingest (run_0fcb70a92be8, intent) consumes them and owns watermarks, secret/PII screening before storage, extractors, graph, install-time backfill, follow-mode hook and CLI."
- `memoryfold::memos` at `memoryfold/src/memos.rs` — the session-ingest surface today.
- `intent-core::memory::store` at `intent-core/src/memory/store.rs` — the typed write path.

## 1. Where the pieces live today

```
                                   ┌─────────────────────────┐
Claude Code / Codex / OpenCode /   │ opsfold::session_episodes │
Pi transcripts (JSONL on disk)     │  episode.rs:171         │
                                   │  episodes_of_session()  │
                                   └────────────┬────────────┘
                                                │ Vec<Episode>
                                                ▼
                                ┌───────────────────────────────┐
                                │ memfold::memos::MemCube       │
                                │  memos.rs:189 ingest_session  │
                                │  trust-and-safety screen       │
                                │  PII redaction                │
                                │  → MemoryStore::ingest         │
                                └────────────┬──────────────────┘
                                             │ MemoryOp::Add
                                             ▼
                                ┌───────────────────────────────┐
                                │ memoryfold::MemoryStore       │
                                │  lib.rs:857 ingest            │
                                │  BM25 + 4-signal search       │
                                │  supersede/retract tombstones  │
                                └───────────────────────────────┘
```

There is also a parallel pipeline for **publishing** transcripts as a dataset:

```
transcripts (JSONL)  →  opsfold::integrations::publish (integrations.rs:3848)
                     →  Lorelake (sangdb) as one episode per sample
                     →  dataset manifest commits last
```

`opsfold::integrations::publish` reads transcripts, runs `episodes_of_session`, and writes each episode as a `SampleSpec` to a `Lorelake` content-addressed dataset. The struct doc at `integrations.rs:3676` is explicit about provenance: only what the transcript proves is tagged (`errored`, `interrupted`, `redundant`, `tool:<name>`); `good` is a HUMAN tag.

What is **not yet built** between the two pipelines:

- The published samples are dataset samples, **not memories**. They sit in Lorelake.
- `MemCube::ingest_session` takes typed `SessionTurn` inputs, not `Episode`s.
- The watermarks ("last read session, last read transcript sha256") live with the reader layer (`session-readers` worker per `DWtyQVkUmWcPW323DR7H4k`), not the writer layer.
- There is no `iotaDB` writer yet. The `mf-durable` worker at the same Operately doc is the planned home.

## 2. The four stages and which improvement slots in where

### Stage A: ingest (transcript → Episode → dataset sample)

Real, today. `opsfold::session_episodes::episode::episodes_of_session` at `fold/jev-serve/opsfold/src/session_episodes/episode.rs:171` splits a transcript at human-ask boundaries. Each `Episode` carries `ask`, `reply`, `next_ask`, `calls`. `opsfold::integrations::publish` at `integrations.rs:3848` writes each passing episode as a dataset sample.

**No improvement slots in here from the ranked list** — this is the read-side and it already works on the data we have.

### Stage B: extract (Episode → candidate MemoryRecord + candidate Relationship)

The seam: `MemCube::add` at `memoryfold/src/memos.rs:140` is the entry point, but it takes a pre-built `MemoryRecord` — there is no `Episode → MemoryRecord` extractor. Today `MemCube::ingest_session` at `memos.rs:189` is a deterministic sentence splitter: each sentence becomes a `MemoryRecord` with `source_id = "session:<s>:turn:<t>:sentence:<n>"`. No LLM call.

**This is where the Graphiti / Zep / mem0-style improvements live.** Specifically:

| Improvement | Stage B.1 (closed-form extract) | Stage B.2 (LLM extract) |
|---|---|---|
| Bi-temporal validity (#1) | add `valid_at` / `invalid_at` to `MemoryRecord`; `MemCube` carries the windowing rule | LLM pass fills `valid_at` (the `_extract_edge_timestamps` analogue) |
| Episode provenance (#2) | thread `episode_id` through `MemoryRecord` | optional; episodes already carry `name` |
| Entity graph (#3) | `extract_entities` (already at `memoryfold/src/lib.rs:1246`) lifts `entity_key`; `Relationship::relate` from `sangdb/src/ontology/relationships.rs:67` writes the edge | LLM pass extracts the relation |
| Sleep-time summarisation (#4) | n/a — this is the write path | yes — summarisation is a job that reads N episodes and writes 1 |
| Pinned blocks under a byte budget (#6) | the assembler itself lives at the *prompt-build* side, not here | n/a |
| Query-time graph expansion (#8) | n/a — read-side | n/a |
| Rerank (#9) | n/a — read-side | n/a |
| Real dense semantic (#7) | depends on the model | n/a |

### Stage C: write (candidate records → typed store)

Real, today. `MemoryStore::ingest` at `memoryfold/src/lib.rs:857` is the closed-form 2×2 table. The four outcomes `MemoryOp::{Add, Noop { .. }, Supersede { .. }}` are the operations the closed form emits; `retract` is the manual operation.

`intent-core::memory::store` is the equivalent for the intent-side path. Its `WritePath` (at `intent-core/src/memory/store.rs:387`) is the only way `class`, `origin`, `author`, `body_hash` are set; a caller cannot pass them. The provenance gate is structural: an agent write without a receipt is refused at `intent-core/src/memory/store.rs:144`.

**The improvements for Stage C are schema/data-model changes:**

- Bi-temporal validity (#1) adds two columns to the on-disk schema.
- Episode provenance (#2) adds a `episode_id` index.
- Entity graph (#3) adds an `entity_key` index and a `Relationship` store.
- Sleep-time summarisation (#4) adds a `SagaNode`-equivalent summary record type.

### Stage D: query (the agent asks the recall)

Real, today. `MemoryStore::search` at `memoryfold/src/lib.rs:970` is BM25 + 4-signal fused. `FusionModel::default()` is the lexical-only baseline (`RESULTS.md` row 2).

**The read-side improvements slot here:**

- Bi-temporal validity (#1) gates by `valid_at`/`invalid_at`.
- Episode provenance (#2) returns episode context (the `reply`, the `next_ask`) with each hit.
- Entity graph (#3) — at query time, also.
- Query-time graph expansion (#8).
- Rerank (#9).

## 3. The OpenCode-DB rule and what "verified" means

The standing rule is: **do not delete or move the OpenCode database (~/.local/share/opencode) until traces have been converted to a dataset and the dataset into memories, lessons and graph, and that is verified.** The verification has three legs:

1. **Dataset is real.** A `Lorelake` content-addressed manifest at `datasets/<id>/manifest.json`, samples at `datasets/<id>/samples/<name>`, each sample's body a verbatim Episode. Tags are `tool:<name>`, `errored`, `interrupted`, `redundant`, `needs-review`. The four content kinds are `text/markdown`, `application/jsonl`, the Lorelake chunks are sha256 addressed.

2. **Memories are real.** Every passing Episode from the OpenCode database is also fed through `MemCube::ingest_session` and the resulting `MemoryOp::Add` records sit in `~/.local/share/memoryfold/store.jsonl` (post PR 3). The set of memory records is derived; the original Episode is the source of truth.

3. **Graph is real.** For each Episode whose `ask` mentions a named entity, the `extract_entities` lift produces an `entity_key`; the `Relationship::relate` writes the edge. Today this is a no-op (no LLM extractor in the path); when the LLM extractor lands (owner decision), the graph is built.

Only after all three legs are verified can the OpenCode database be archived. The owner rule is hard; the verification gate is recorded as `verified` only when the `iotalake-full-proof-and-CtL0xHIfSxyYQqTfrbiIdD` Operately project reaches `done`.

## 4. Connection points to existing Operately projects

The Operately projects that the work sits in front of:

- **`intent-memory-index-query-CJiZ9K6YNTqfBSMUwyZDlz`)**: the spec-suite for index, query, and orchestration. The README states the existing homes (BM25 to memoryfold, semantic to sangdb, the claim catalogue to domain-ontologies, the kvlog to kleis) — improvements #1–#4 each pick a home.
- **`consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI`)**: the home of the iotaDB consolidation. Stage C writes through the iotaDB substrate once that lands; today the substrate is `~/.local/share/memoryfold/store.jsonl` per the persistence fix at PR 3 (`DWtyQVkUmWcPW323DR7H4k`).
- **`serving-web-scale-index-a-B5rDd9fxLcMetxyxR56V9v`)**: the BM25 lexical bake-off home (`SV-M2`). The named lexical baseline lives there.
- **`embedding-plane-one-for-ELFfa0hSEGfWQdrC71whbc`)**: the embedding server home. Real dense semantic arm (#7) and sleep-time summarisation (#4) gate here.
- **`pageindex-style-tree-in-DeTt6ZKxPaYfQogFXRMuDq`)**: the doctree home. Tree-walk is part of the retrieval stack; the W49 measurement is recorded there.
- **`iotalake-full-proof-and-CtL0xHIfSxyYQqTfrbiIdD`)**: the verification home for the OpenCode-DB rule.

The plan is: this report's improvements → Operately tasks in the right project → one Pi-worker-sized task per improvement → each task has a three-column check (quality, speed, baseline), a negative control, a dependency list, a "do NOT touch" list, and a commit hash. The next document enumerates them.

## 5. COULD NOT VERIFY register (specific to this pipeline doc)

- S-1: Whether the `wk-sat-durable-state` or `mf-durable` worktree (mentioned in `DWtyQVkUmWcPW323DR7H4k`) is the destination of the iotaDB writer today; I have not read those worktrees' code. The Operately doc says "the iotaDB writer is to be built" so this remains **UNVERIFIED** until that worker lands.
- S-2: Whether the `session-readers` worker (`run_9ba264bf40f7`) commits to a Lorelake dataset directly or through `opsfold::integrations::publish`. The `opsfold::integrations::publish` path exists; the worker may use a different surface.
- S-3: The exact shape of `secret/PII screening before storage`. `MemCube::add` at `memoryfold/src/memos.rs:140` runs `screen::probe` then `pii.redact`; the worker may add a second pass. **UNVERIFIED**.
- S-4: Whether the `wk-sat-durable-state` worktree has a follow-mode hook installed in this checkout. **UNVERIFIED**.
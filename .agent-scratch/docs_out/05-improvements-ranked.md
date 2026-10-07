# Ranked improvements to memoryfold / intent / sangdb ontology store, each with a named gate against our current numbers

Standing rule: every improvement claims a three-column gate (quality, speed, baseline) on a **named** benchmark we can run today, against our **named** lexical-only baseline of `LongMemEval-S evidence_recall = 0.850` / `LoCoMo evidence_recall = 0.580` at `k=10` (`memoryfold/RESULTS.md`). The hash-cosine RRF arm and the ridge-fit arm are **failed arms** and **NOT** a baseline; the anti-loop rule prevents re-proposing them.

A number on a vendor benchmark (mem0 94.4 on LongMemEval) is **DISPUTED** in this report and is **not** a baseline. Improvements must reproduce against our own harness or the comparison is invalid.

Improvements are ordered top-down by **expected payoff**. Each has: a mechanism, the evidence that motivates it, the cheapest experiment, the three-column gate, the negative control that must go red, the dependencies, and the kill criterion.

## 0. The preflight to all improvements

| Gate / artefact | Owner-decision needed |
|---|---|
| Embedding server (Spec-X's owner decision OD-X1) | **BLOCKING** for `EmbedderSpec.real_dense_arm`. Without a server, no dense arm fires |
| A real embedding model with measured recall on our eval set | **BLOCKING** for `EmbedderSpec.real_dense_arm`. Qwen3-Embedding-0.6B is the day-one candidate; Australian eval set not built |
| iotaDB consolidation | **BLOCKING** for `EpisodicProvenance.iotadb_storage`. Today the store is JSONL on disk |
| Build box (10.0.63.45) reachable | **BLOCKING** for any gate that requires `cargo test` or `cargo run --release` |

These are owner decisions, not engineering ones. The ranked list assumes they are met; each improvement notes which decisions it depends on.

---

## 1. Bi-temporal validity on memory facts (not just tuples)

**Mechanism.** Add `valid_at: Option<i64>` and `invalid_at: Option<i64>` to `MemoryRecord`. The current `MemOpsPolicy::Supersede` writes a tombstone and a `superseded_by` map; bi-temporal replaces the map with two timestamps. The conflict resolver runs at ingest time and is the same shape Graphiti uses (`graphiti_core/utils/maintenance/edge_operations.py:547` `resolve_edge_contradictions`).

**Why it should help.** Two facts with overlapping valid windows today produce `Supersede` because session is later; bi-temporal produces `NONE` if the windows don't overlap and `Supersede` only if they do. Knowledge-update questions on LongMemEval (`mem0/docs/core-concepts/memory-evaluation.mdx:91`) score 93.6 in the additive-only architecture precisely because the old fact "still surfaces alongside the newer one." Bi-temporal gives a clean retrieval-by-valid-time answer instead.

**Cheapest experiment.** Add `valid_at` / `invalid_at` to `MemoryRecord`; reuse `Tuple::holds_at` semantics; add a `valid_at(t)` query on `MemoryStore` that filters at scan time. No model call. Two days' work.

**Three-column gate on LongMemEval-S + LoCoMo.**

| Column | Baseline (lex-only) | Target | Dataset |
|---|---|---|---|
| Quality (evidence_recall @k=10) | 0.850 / 0.580 | ≥ 0.870 / ≥ 0.605 (knowledge-update and temporal categories should move most) | LongMemEval-S, LoCoMo |
| Speed (median µs) | 28,925 / 8,061 | ≤ 32,000 / ≤ 9,000 (one extra filter, postings unchanged) | same |
| Baseline | lexical-only `FusionModel::default()` | same | same

**Negative control.** A corpus with disjoint valid windows must answer the same query at `t=0` and `t=end` and the result sets must differ by exactly the records whose window contains `t`. A test that mutates `now` to a fixed date must red.

**Dependencies.** `MemoryRecord` schema bump; `MemoryIndex` (intent) re-derives; `Lorelake` schema migration for the iotaDB side.

**Kill criterion.** If held-out subset does not beat the lexical baseline by ≥2 percentage points on either dataset, stop.

## 2. Episode provenance: link every memory back to a typed `Episode`

**Mechanism.** Define `Episode { id, group_id, created_at, valid_at, source_description, name, body }` as the FIRST-CLASS unit a memory is derived from. `MemoryRecord` gains `episode_id: Option<String>`. The pipeline (`opsfold::session_episodes` at `fold/jev-serve/opsfold/src/session_episodes/episode.rs`) already produces `Episode` with `name`, `index`, `ask`, `reply`, `next_ask`, `calls` — port it in front of `MemoryStore::ingest`.

**Why it should help.** Today `MemoryRecord.source_id` carries the LoCoMo `D3:14` string; w49-work's `Hit` carries `source_id: Option<String>` and `metadata: Vec<(String, String)>` (`w49-work/src/lib.rs:263`); but a typed `Episode` lets the retriever return the surrounding turns (`next_ask`, the `calls`) as context, which is what Zep's `compose_search_context` does in `benchmarks/longmemeval/zep_longmem_eval.py:316`–`:347` (synthesises the LLM prompt from edges + nodes).

**Cheapest experiment.** Add `Episode` to memoryfold; thread `episode_id` through `MemoryRecord::from_text` and `Hit`. Use `opsfold::session_episodes::episode::episodes_of_session` as the loader. Add a context-window builder that returns the episode's `reply` (or the next episode's `ask`) when the hit's source_id is a session-turn coordinate.

**Three-column gate.**

| Column | Baseline | Target | Dataset |
|---|---|---|---|
| Quality (hit's `episode_context` recall) | 0.850 / 0.580 | ≥ 0.870 / ≥ 0.605 | LongMemEval-S, LoCoMo |
| Speed (median µs) | 28,925 / 8,061 | ≤ 35,000 / ≤ 10,000 (one episode lookup per hit) | same |
| Baseline | lexical-only | same | same

**Negative control.** Mutate `episode_id` to a non-existent uuid; the context-window lookup must return empty and the score must not change.

**Dependencies.** `opsfold` lives at `fold/jev-serve/opsfold/src/session_episodes` — vendor it as a path dep in memoryfold, or port the ~1700 lines (the module doc counts it).

**Kill criterion.** If the held-out measure does not move, stop. The connection between `Episode` and `MemoryRecord` may be metadata overhead the user doesn't pay for at retrieval.

## 3. Entity graph: a typed edge between two memories (Zanzibar-style)

**Mechanism.** Reuse the sangdb ontology `Relationship` store (`sangdb/src/ontology/relationships.rs:67`–`:138`) as the entity-edge store. Each `MemoryRecord` carries an `entity_key` (the entity it talks about); a `Relationship` between two `entity_key`s is a typed edge with `valid_from` / `invalid_at`. At retrieval time, fuse with BM25: take the BM25 top-k, then for each hit's `entity_key` expand one hop in the Relationship store and re-rank.

**Why it should help.** Graphiti's `EDGE_HYIDID_SEARCH_NODE_DISTANCE` (`graphiti/search_config_recipes.py:125`) reranks BM25 hits by graph distance and reports wins. mem0's entity store is a vector store that "boosts memories linked to entities in the query" (`mem0/docs/core-concepts/how-it-works.mdx:60`); even without a real graph, the boost helps on entity-centric queries.

**Cheapest experiment.** Add `entity_key` derivation to `MemoryRecord::from_text` (the existing `extract_entities` at `memoryfold/src/lib.rs:1246` is the seed). Add a `search_over_relations` helper that, given a hit, walks one hop in the Relationship store and returns the additional memories as candidate ranks. One week.

**Three-column gate.**

| Column | Baseline | Target | Dataset |
|---|---|---|---|
| Quality | 0.850 / 0.580 | ≥ 0.880 / ≥ 0.615 (the entity-rich LoCoMo questions should move) | LongMemEval-S, LoCoMo |
| Speed | 28,925 / 8,061 | ≤ 36,000 / ≤ 11,000 (one RelationStore scan per hit) | same |
| Baseline | lexical-only | same | same

**Negative control.** Remove the `search_over_relations` call; the fused score must equal the lexical-only score.

**Dependencies.** The sangdb ontology `Relationship` store is the substrate (`sangdb/src/ontology/relationships.rs`). Today memoryfold does not depend on sangdb; adding the dep is the simplest path. The owner must decide whether sangdb moves into the memoryfold tree or stays separate (Operately project `consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI` is the home of that decision).

**Kill criterion.** If the held-out measure does not move, stop. A pure BM25 + entity-boost is unlikely to beat a real BM25 alone on multi-hop if the entity boost is a noisy cosine.

## 4. Sleep-time / reflection: nightly saga summarization

**Mechanism.** Port `graphiti_core/graphiti.py:499` `summarize_saga`. The minimal version: a job that reads episodes added since the last watermark, calls an LLM (the owner's embedding-model decision), writes a `SagaNode`-style `summary` record into the memory store, and advances two watermarks (wall-clock for the filter, episode-time for the public watermark). Commit back to the store as a `MemoryRecord` with a `memory_kind = Saga` and the source episodes as evidence.

**Why it should help.** Today's memorystore grows linearly; multi-session questions on LongMemEval-S (`multi_session` 88.0 in mem0's numbers) and multi-session reasoning on BEAM-10M (`26.1`) deteriorate without summarisation. The `LANDSCAPE-W49-R3` report (`w49-work/docs/landscape-w49-round3-done.md`) measures landscape retrieval at the corpus level, not the session level — a sleep-time saga summarisation is the missing piece for `multi_session`.

**Cheapest experiment.** Read `opsfold::session_episodes::episode::Episode` rows since the last watermark, build a 1K-token text from their `ask` + `reply`, write a single `MemoryRecord { text: summary, source_id: "saga:N", session: source_t }`. One week.

**Three-column gate.** The unit is a different one. We measure not retrieval recall on LongMemEval-S, but:

| Column | Baseline | Target | Dataset |
|---|---|---|---|
| Quality (held-out, last-source episodes' recall) | 0.850 / 0.580 | ≥ 0.890 / ≥ 0.625 (the held-out group is the ones beyond the watermark) | LongMemEval-S, LoCoMo |
| Speed (query µs over a 50k-record store) | n/a today | ≤ 60,000 | our synthetic long-store |
| Baseline | undefined today | same | same |

**Negative control.** Run the saga summarisation twice on the same input; the watermark must NOT advance a second time.

**Dependencies.** An LLM endpoint; the embedding-plane owner's model decision.

**Kill criterion.** If the held-out (post-watermark) recall does not move, stop. Reflection can also be a memory leak if the summariser drops detail the user needed.

## 5. Pinned core-memory blocks assembled under a byte budget

**Mechanism.** Port `letta-code/src/agent/memory.ts:31` `MEMORY_BLOCK_LABELS = ["persona", "human"]` as a memoryfold feature. Add `MemoryBlock { label, value: String, byte_budget: usize }`. The retriever returns a tuple `(Vec<Hit>, Vec<MemoryBlock>)` and the prompt assembler concatenates blocks first, then hits, and trims the last hit until the budget fits. The byte budget is named in the source.

**Why it should help.** Pinned blocks are always-on context (the persona, the project) — they belong in front of every prompt. Without them, the LLM must re-derive "who am I" and "what is this project" from retrieved hits every turn. The cost is not measured; the benefit is "the LLM doesn't drift."

**Cheapest experiment.** Add `MemoryBlock` as a `Vec<(String, String)>` indexed in the store with a `byte_budget` field on the assembler. Measure "drift" as the cosine between consecutive prompts' token distributions, before and after. Two days.

**Three-column gate.**

| Column | Baseline | Target | Dataset |
|---|---|---|---|
| Quality (drift reduction) | undefined today | ≥ 0.20 cosine reduction over 5-turn windows | synthetic 5-turn fixture |
| Speed | n/a | ≤ 1 ms | same |
| Baseline | same | same | same |

**Negative control.** Remove the pinned block; the drift metric must revert to baseline. Add a fixed-budget 0; the prompt must be empty.

**Dependencies.** A measure of drift (mean cosine over consecutive turn prompts). That requires an embedding model — back to Spec-X.

**Kill criterion.** If drift does not reduce, stop. The pinned block may not pay for the byte cost.

## 7. (was 6, dropped — re-proposed failed arm) Real dense embedding arm

The current hashed-cosine arm at `memoryfold/src/lib.rs:1267` is a **failed arm** per `RESULTS.md`. Re-proposing a denser semantic with a real embedding model is **not** the same class — it is a new class. Listed at the head as `EmbedderSpec.real_dense_arm`, gated on the embedding-plane owner's decision. Anti-loop rule permits it because the *mechanism* differs (real model vs 64-slot hashed features). The gate is **stricter**: beats the lexical baseline on LongMemEval-S held-out by ≥ 2 pp AND on LoCoMo held-out by ≥ 2 pp; otherwise dropped. RRF with a real embedding is also gated separately.

## 8. Query-time graph expansion

**Mechanism.** A graph-backed RAG step: at query time, run BM25 to get k=20 candidates, run `RelationshipStore::expand_at` (one-hop) on each candidate's `entity_key`, re-rank with the union. Memoryfold's `search_over(&[usize], ...)` at `lib.rs:1018` already supports candidate-id–only retrieval, so the expansion step composes naturally.

**Why it should help.** The BM25 candidate-set covers entity-matches; the graph step covers structural matches. Entity-rich queries (LoCoMo's multi-hop) should move most.

**Three-column gate.** Same as `EntityGraph` row, but the mechanism is at query time, not at write time. The two are complementary; build entity graph first, then query-time expansion.

**Negative control.** Same as EntityGraph.

**Dependencies.** EntityGraph first.

**Kill criterion.** If the held-out measure does not move, stop.

## 9. Rerank: a small cross-encoder

**Mechanism.** Wire a `CrossEncoder` reranker as a final pass on `FusionModel::fit`'s top-k. Graphiti's `EDGE_HYIDID_SEARCH_CROSS_ENCODER` at `graphiti/search_config_recipes.py:144` is the same shape. Memoryfold already has a 5x5 ridge fit at `lib.rs:319`; a cross-encoder is a model that scores (query, head) directly.

**Why it should help.** Today the fusion is BM25 + 4-signal + entity; a cross-encoder is the last-mile ranker. Graphiti documents `cross_encoder` as one of the rerankers.

**Three-column gate.**

| Column | Baseline | Target | Dataset |
|---|---|---|---|
| Quality | 0.850 / 0.580 | ≥ 0.870 / ≥ 0.600 | LongMemEval-S, LoCoMo |
| Speed | 28,925 / 8,061 | ≤ 50,000 / ≤ 15,000 (one model call per hit × k) | same |
| Baseline | lexical-only | same | same |

**Negative control.** Replace the cross-encoder with a constant zero; the score must equal the lexical-only score.

**Dependencies.** A cross-encoder model. Owner decision.

**Kill criterion.** If the held-out measure does not move, stop. Reranking without a semantic arm often doesn't pay.

## 10. (DROPPED) Lessons learned + reflection over old memories

Listed for completeness: not recommended. The Letta reflection subagent exists because Letta has a model-backed pipeline; we don't. Build sleep-time summarisation (item 4) first; only then consider a lessons layer.

---

## Order of work

1. **Bi-temporal validity** (1) — pure data-model work; does not require a model decision.
2. **Episode provenance** (2) — reuses `opsfold::session_episodes`; pure data-model and library work.
3. **Entity graph** (3) — reuses sangdb ontology's `Relationship` store; one cross-module wiring.
4. **Sleep-time summarisation** (4) — gated on the embedding-model owner decision.
5. **Pinned blocks under a byte budget** (6) — gated on the embedding-model owner decision (for drift measurement).
6. **Query-time graph expansion** (8) — depends on entity graph.
7. **Rerank** (9) — depends on the embedding-model decision.
8. **Real dense semantic arm** (7) — gated on the embedding-model decision; *strictest gate* because the failed arm sits in the same slot.

## COULD NOT VERIFY register (specific to the ranked list)

- R-1: I have not run `for_each_group` on the synthetic 50,000-record store; the speed estimate for #4 is a guess.
- R-2: I have not measured "drift" between prompts; the #6 estimate is qualitative.
- R-3: I have not run the embedding plane against LongMemEval-S; the #7 gate assumes an unmeasured model.
- R-4: The "should move most" column is qualitative; I have not run the per-category analysis on memoryfold's own results.
- R-5: All "depends on owner decision" gates assume the owner reads the gating document (this one) and approves.
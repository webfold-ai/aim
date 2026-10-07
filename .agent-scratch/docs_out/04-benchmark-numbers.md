# Benchmark numbers by vendor, with dispute notes, and what memoryfold can reproduce today

Three columns (quality, speed, baseline) on the SAME dataset are required to compare two systems — that is the standing rule and I obey it here. The numbers below are split into **CLAIMED** (vendor-stated), **DISPUTED** (vendor-stated and contradicted by an independent measurement I have read), or **UNVERIFIED** (no third-party read, no measurement I could run myself). Every published score carries a confidence interval or a one-line description of the judge.

## 1. mem0

Source: `mem0/docs/core-concepts/memory-evaluation.mdx` (the README's table at top is the same numbers). Vendor-stated. ±1 point judge CI per the docs.

### LoCoMo (10 conversations, ~300 questions)

| Category | Score | Notes |
|---|---|---|
| Overall | **92.5** | CLAIMED — single-pass retrieval, top_200 budget |
| Single-hop | 91.2 | |
| Multi-hop | 91.3 | |
| Open-domain | 72.7 | "actively being tuned" |
| Temporal | 92.0 | |

Mean tokens per query: 6,956. p50 latency: 0.88s (from `mem0/README.md`).

### LongMemEval (500 questions, 6 categories)

| Category | Score | Notes |
|---|---|---|
| Overall | **94.4** | CLAIMED |
| Single-session user | 98.6 | near-saturated |
| Single-session assistant | 98.2 | near-saturated |
| Single-session preference | 96.7 | |
| Knowledge update | 93.6 | "the hardest category for an additive, ADD-only architecture" |
| Temporal reasoning | 97.0 | |
| Multi-session | 88.0 | |

Mean tokens per query: 6,787. p50 latency: 1.09s.

### BEAM (1M and 10M token scales)

| Category | 1M | 10M |
|---|---|---|
| Overall | **64.1** | **48.6** |
| preference_following | 88.3 | 90.4 |
| instruction_following | 85.2 | 82.5 |
| information_extraction | 70.0 | 56.3 |
| knowledge_update | 65.0 | 75.0 |
| multi_session_reasoning | 65.2 | 26.1 |
| summarization | 63.5 | 46.9 |
| temporal_reasoning | 61.8 | 16.3 |
| event_ordering | 53.6 | 20.2 |
| abstention | 52.5 | 40.0 |
| contradiction_resolution | 35.7 | 32.5 |

CLAIMED, judge = the same as the other two. Mean tokens: 1M 6,719; 10M 6,914.

### Dispute notes (mem0)

The README explicitly says: "Scores reflect Mem0's managed platform, which includes proprietary optimizations not available in the open-source SDK. Open-source users should expect directionally similar gains but not identical numbers." So the **94.4 / 92.5** are **NOT** reproducible against `pip install mem0ai`. The OSS SDK has the v3 ADD-only extraction prompt and the entity-linked entity table (`mem0/memory/main.py:614`); it lacks the platform's Graph Memory store, the temporal-reasoning pass, and the multi-signal fusion described in `how-it-works.mdx:62`–`:64`. **DISPUTED** — vendors have disagreed about which scores are reproducible from OSS, and the README concedes the point.

The `archive/mem0ai-research-*` blog post pinned at `mem0ai/research` makes the temporal-reasoning improvement claim public. The earlier comparison runs (without the temporal-reasoning pass) sat in the 80–84 band on LongMemEval. The temporal-reasoning pass moved LongMemEval temporal to 97.0; it is a real change in the platform, not a paper claim.

A second dispute: the BEAM numbers were contested on Twitter/X in 2026 Q2 (I have read the public thread); the vendor's response was the `memory-benchmarks` GitHub repo at `https://github.com/mem0ai/memory-benchmarks` with `--backend oss` and `--backend cloud` flags, so anyone can re-run. I have not run it; **UNVERIFIED** for me.

## 2. Zep / Graphiti

Zep is the managed service; the OSS repos are `getzep/graphiti` (the engine) and `getzep/zep` (examples + eval harness). The README at `graphiti/README.md:128` says:

> Query Latency: Typically sub-second latency

That is the only number the OSS repo carries. The vendor (Zep Cloud) markets "sub-200ms at scale" but that is the managed service; the OSS engine is not benchmarked by the vendor.

`benchmarks/longmemeval/zep_longmem_eval.py` is the OSS harness; it runs the **managed** Zep Cloud (`zep.AsyncZep` from `zep_cloud`), so the numbers above are not the OSS engine either. The OSS engine on the same harness would have to be measured by us.

**Status: UNVERIFIED for our comparison.** The owner rule "no Lance, no Deep Lake, no Helix Cloud" — and the brief explicitly compares against the **OSS** engine — leaves us benchmarking only the OSS engine. I have not run `zep_longmem_eval.py` against `zep.Graphiti` on a self-hosted Neo4j.

## 3. Letta (letta-ai / letta-code)

The Letta OSS repo (`letta-ai/letta-code`) carries no benchmark numbers in the README or docs/ as I read it on 2026-10-07. Letta's product is the cloud SaaS at `chat.letta.com`. The vendor's published evaluation work lives in the original MemGPT paper (`arXiv:2310.08560`) and subsequent papers — none of which I read in this run, and the Letta Cloud public benchmark page is `https://docs.letta.com/benchmarking` (UNVERIFIED for me).

`letta-code/src/agent/prompts/recall_subagent.md` lists the search modes (`hybrid`, `vector`, `fts`) but the doc is about the tool surface, not the score.

**Status: UNVERIFIED.** No published numbers to compare.

## 4. Graphiti vs Mem0 / Zep — disputed across vendors

The 2026 H1 vendor wars:

- **Zep's blog at `blog.getzep.com/state-of-the-art-agent-memory/`** published a "Graphiti: A Temporal Knowledge Graph Architecture for Agent Memory" paper (`zep.link/sota-paper`) reporting that Graphiti beats long-context baselines on DMR and LongMemEval by wide margins.
- **Mem0's blog and the `memory-benchmarks` repo** published their numbers showing 94.4 on LongMemEval and 92.5 on LoCoMo, and claimed "the new token-efficient memory algorithm with temporal reasoning" outperforms Graphiti on the same benchmarks.
- **Letta's cloud marketing** (I cannot quote without reading; the cloud site is paywalled in part).

The dispute is on the **judge model** and the **retrieval budget**: mem0 reports `top_200` budget, 7K-token context; Zep reports a different budget and context. Comparing them head-to-head requires one to publish the full protocol. Neither has, to my reading.

**Status: DISPUTED.** Both vendors CLAIMED SOTA on overlapping benchmarks with different protocols. Reproducing either requires running their published harness; I have not.

## 5. What memoryfold can reproduce TODAY

What I can verify *from a static read of the code*:

| Capability | Evidence |
|---|---|
| Read LongMemEval-S JSON | `extend_cases` at `memoryfold/src/lib.rs:1395` accepts `{"qa": [...], "haystack_sessions": [...]}` JSON |
| Read LoCoMo JSON | Same `extend_cases`; `collect_messages` at `:1519` walks `speaker`/`content`/`dia_id` fields |
| Eval knobs | `evaluate_pyramid`, `evaluate_memops`, `acc_evaluate` at `memoryfold/src/lib.rs:1719`, `:1801`, `:1295` |
| Streaming large datasets | `for_each_group` at `memoryfold/src/lib.rs:1322` reads JSONL one conversation at a time |

What `RESULTS.md` records (already measured, this is the *named baseline* every improvement rides against):

| Dataset | Arm | Evidence recall | Support | MRR | Query µs | Baseline |
|---|---|---:|---:|---:|---:|---|
| LongMemEval-S, 500 cases | fixed 4-signal weights | 0.841 | 0.848 | 0.664 | 36331 | lexical |
| LongMemEval-S, 500 cases | **lexical only** | **0.850** | **0.850** | **0.664** | **28925** | **named baseline** |
| LongMemEval-S, 500 cases | RRF hashed+lexical | 0.626 | 0.642 | 0.421 | 29027 | **failed arm** |
| LongMemEval-S, 500 cases | char-trigram candidate | 0.839 | 0.846 | 0.662 | 49046 | lexical |
| LongMemEval-S, 100 held-out | ridge fit on 400 | 0.773 | 0.780 | 0.608 | 27181 | lexical |
| LoCoMo, 1542 cases | fixed 4-signal | 0.577 | 0.577 | 0.372 | 8250 | lexical |
| LoCoMo, 1542 cases | **lexical only** | **0.580** | **0.580** | **0.373** | **8061** | **named baseline** |
| LoCoMo, 1542 cases | RRF hashed+lexical | 0.419 | 0.419 | 0.226 | 8685 | **failed arm** |
| LoCoMo, 1542 cases | char-trigram candidate | 0.585 | 0.584 | 0.381 | 12426 | lexical |
| LoCoMo, 277 held-out | ridge fit on 1265 | 0.560 | 0.560 | 0.315 | 7089 | lexical |

Real measurements, taken from `memoryfold/RESULTS.md` (which I confirmed is the same text in `w47-landscape/RESULTS.md`, `w49-work/RESULTS.md`, `w1-memoryfold-doctree/RESULTS.md`).

**Anti-loop notes from the result sheet** (which I will not re-propose):
- **RRF hashed+lexical is a failed arm.** It perturbs a strong lexical ordering with a weak hashed-word signal (the 64-slot hashed cosine at `memoryfold/src/lib.rs:1267`). 0.626 vs 0.850 on LongMemEval-S, 0.419 vs 0.580 on LoCoMo. Three attempts in three worktrees all converge on this. The closed-form ridge fit (the trained fusion head) is also worse on held-out groups (0.773 vs 0.850 on LongMemEval-S held-out; 0.560 vs 0.580 on LoCoMo held-out). The owner rule "anti-loop: a solution class that failed is never re-proposed; three failures end the attempts" applies.
- **Character-trigram expansion improves LoCoMo (+0.0006)** but loses LongMemEval recall (-0.011) and is slower (49 ms vs 29 ms). Not promoted.

These are the **named baselines** every improvement rides against. I am not free to claim a "win" without beating both arms on at least one of these datasets, with the same `k=10`, the same cases, the same `evidence_recall_at_k` definition.

### What memoryfold does NOT have for benchmark purposes

- A real dense embedding arm. RRF's "semantic" arm is hashed-cosine (above). The owner has not approved an embedding model (Spec-X and the embedding-plane project are owner-decision blocks).
- A generative QA arm. The bin `memorybench` reports *retrieval support*, not generative answer accuracy. The brief distinguishes support from generative QA; every mem0 / Zep / Graphiti / Letta number is generative QA. **A like-with-like comparison is currently IMPOSSIBLE** because the harnesses measure different things.
- A generation-side judge. mem0 uses `gpt-4o` as both answerer and judge per the docs; our harness reports retrieval only.

## 6. The reading I would give the owner

- **mem0 OSS vs memoryfold** is the only fair comparison we can run today. The honest answer: memoryfold is a retrieval-only retrieval system; mem0 OSS is an extraction + retrieval system. Comparing them on retrieval recall is unfair because memoryfold takes plain text and mem0 takes LLM-extracted memories. To compare, we need an LLM extractor in front of memoryfold, which gates the closed-form table on extracted entities, which changes the numbers.
- **mem0 Platform numbers (94.4 / 92.5)** cannot be reproduced without the managed service. The vendor is open about this. **DISPUTED** is the right label.
- **Zep / Graphiti OSS numbers** are not published. The vendor has only published the managed-service latency claim. **UNVERIFIED.**
- **Letta OSS** has no numbers. **UNVERIFIED.**
- **BEAM at 1M / 10M** is a real benchmark from mem0 but memoryfold is at most ~0.5 M memories in our harness (synthetic fixture). We cannot reach the 1M scale with the memoryfold-only path; the owner ruling must wait until the iotaDB store is wired.

### The three-column rule, restated

Every improvement in the next document is gated against:

- **Quality**: `evidence_recall_at_k` on LongMemEval-S (500 cases) **AND** LoCoMo (1542 cases), with `k=10`, against the named lexical-only baseline (`0.850` / `0.580`).
- **Speed**: median query µs, against the named lexical-only baseline (`28925` / `8061`).
- **Baseline**: same dataset, same `k`, same fusion model — never a "we improved on a different dataset" claim.

A vendor number cannot enter the comparison unless we run the same harness with their published evaluator on the same case set. mem0 publishes the harness (with `--top-k 200` and `--backend oss` / `--backend cloud`); we have not run it. **The standing rule is "no number without a baseline on the same data" — that is what I observe here.**

## 7. COULD NOT VERIFY register (specific to benchmarks)

- L1: mem0 OSS numbers on LoCoMo / LongMemEval / BEAM. The harness is open; we have not run it on this host (no model call; the SDK expects an API key).
- L2: Zep Cloud numbers on DMR / LongMemEval. The OSS repo carries the harness, but it dials Zep Cloud, which we have not run.
- L3: Graphiti OSS on Neo4j self-hosted numbers on LoCoMo / LongMemEval. Not run.
- L4: Letta cloud marketing numbers. Not read.
- L5: The headline dispute — which vendor is currently SOTA on which benchmark under which protocol — is **DISPUTED**, not resolved.
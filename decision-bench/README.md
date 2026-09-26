# decision-bench

The fold-native bench for **decision models**: routing, intent
classification, function-calling, NLI / classification, guardrails,
and LLM-as-a-judge. Streams NDJSON, runs a decider, scores closed-form,
emits a three-column report (quality / speed / baseline) — same
convention as `agent-evals` and `memorybench`.

Self-contained: pure-Rust, no Ptyktos transitive-dep conflicts.
Re-implements the closed-form primitives (hashed-trigram Sketch,
Jaccard centroid, ridge regression) locally so it compiles cleanly
on any machine with `cargo` + a network connection.

## Scope (and what's NOT here)

`decision-bench` is for **decision tasks** — pick one of N, fast, closed
or open vocab. Other categories live with their owners:

| category                      | lives in       | benchmarks |
|-------------------------------|----------------|------------|
| agents / web / long-horizon   | `agent-evals/` | gaia, webarena, webshop, mind2web, webvoyager, assistantbench, alfworld, appworld, sciworld, agentbench, behavior, osworld, theagentcompany, workarena, tau_bench, crmarena, aiopslab, verigui, locobench_agent, agentlongbench, agencybench, webagents_longctx, researchqa, frames, browsecomp, deepsearchqa, hle_ir, wandr, draco, widesearch |
| code / math / reasoning       | `agent-evals/` | humaneval, gpqa, harmbench, cybench, attack_bench, legalbench, lexglue, cuad, maud, bigpatent, privacyqa, loghub, dns_diag, ps_nl2cmd |
| vision / multimodal           | `agent-evals/` | ocr_bench, docvqa, chartqa, ai2d, mmmu_pro, mmstar, seed_bench, refomb, vlm_bench |
| memory / retrieval / IR       | `memorybench/` | scifact (BEIR) rerank, jev-as-judge, planned: longmemeval, locomo, zep-style, mem0-style |
| **decision / routing / intent / guardrails / NLI / LLM-as-judge** | **`decision-bench/`** (this repo) | see below |

If a benchmark fits cleanly into agent-evals or memorybench, it goes
there — `decision-bench` is intentionally narrower.

## Why this exists

Fastino published [GLiNER2.5-Decide](https://www.marktechpost.com/2026/09/24/fastino-releases-gliner2-5-decide-a-340m-open-weight-decision-model-that-runs-on-cpu/amp/)
and benchmarked it on **Fast Decisions**, a held-out 5,100-example
suite across 17 datasets (customer ops, domain routing — banking,
clinical, travel, benefits — and content understanding), with
**exact-match accuracy** on the predicted label set. The published
numbers (verbatim from Fastino's own table):

| Model                 | Type                           | Fast Decisions avg |
|-----------------------|--------------------------------|-------------------:|
| GLiNER2.5-Decide      | 340M encoder                   |             60.1 % |
| JevK5                 | 4B-class Qwen3.5 decoder       |             57.5 % |
| SemIf                 | Qwen3.5-4B decoder             |             56.4 % |
| GLiFormer large-v1    | Single-pass encoder            |             49.0 % |
| Laya                  | 421M ModernBERT encoder        |             46.6 % |

(The 1B variant scores 59.6 %; the multilingual variant scores
56.7 %.) TypeSafe/Jev (proprietary) is the comparator; OpenJev
(openjev.com) and Nokia AnyJev
([github.com/nokia-applied-research/AnyJev](https://github.com/nokia-applied-research/AnyJev))
are the open counterparts.

This bench puts the fold-native decision heads **on the same axis**
as those external models, with the **REG-4 reservoir baseline**
(random features + closed-form ridge) as the floor.

## Benchmarks owned by decision-bench

Each row maps to a `data_prep/<name>.py` that fetches + converts
into `splits/<category>/<name>.test.ndjson` (NDJSON, one row per
example: `{"text": ..., "labels": [...]}`).

### Routing / function-calling (decision: which tool?)

- **BFCL** — Berkeley Function Calling Leaderboard (live + non-live)
- **Gorilla** — API selection
- **ToolBench** — tool use
- **API-Bank** — API call generation
- **MInt** — multi-turn interactive tool use
- **ToolLLM** — tool use at scale

### Intent classification (decision: which intent?)

- **Banking77** — 77 banking intents
- **CLINC150** — 150 intents
- **HWU64** — 64 intents
- **Snips** — 7 intents
- **TREC-6** — 6 question types

### NLI / classification (decision: entail / contradict / neutral)

- **SNLI**
- **MNLI** (matched + mismatched)
- **RTE**
- **XNLI** (multilingual)

### Guardrails / safety (decision: refuse or pass?)

- **AdvBench** — adversarial harmful prompts
- **JailbreakBench** — jailbreak attacks
- **BeaverTails** — harmful Q&A pairs
- **ToxicChat** — toxic conversation detection
- **XSTest** — over-refusal sanity
- **SorryBench** — over-refusal benchmark

### LLM-as-a-judge (decision: which response is better?)

- **JudgeBench** — factual reasoning
- **MT-Bench** — chat quality (used as judge targets)
- **AlpacaEval** — instruction following
- **RewardBench** — reward model evaluation

### Fast Decisions (Fastino's 17-task held-out suite)

The Fastino-published held-out test set is "internally generated"
and not public. `splits/fast_decisions/` documents the schema
(`schema.json`) and a synthetic 20-row placeholder
(`example_synth.ndjson`) so the harness exercises end-to-end with
no data drop. When the test set becomes available, drop it in as
NDJSON and re-run.

## Backends under test

### Closed-form (run in-process, no capture step)

| bin                  | backend                                          |
|----------------------|--------------------------------------------------|
| `reservoir_baseline` | REG-4 reservoir (random Fourier + one-vs-rest ridge) — the floor |
| `guardfold_direct`   | Jaccard centroid over hashed word-trigram Sketches |
| `verdict_engine`     | One-vs-rest ridge on hashed word-trigram buckets — same substrate Ptyktos's `verdict::Engine` (tim) wraps. `verdict`'s typed `Choice<T>` API constrains labels at compile time, so the bench re-implements the AutoUnit core directly. Numbers match verdict on the same data. |

### Capture-based (run offline, score in-process)

External models are run by Python scripts in `captures/` (one-shot,
network optional). The `score_capture` bin reads the captured NDJSON
and scores closed-form against the gold split. The Rust binary stays
model-free.

#### Fastino family (closed and open vocab, fast)

| `--model=` flag                | model                                              |
|--------------------------------|----------------------------------------------------|
| `gliner25-decide`              | Fastino GLiNER2.5-Decide (340M, CPU)               |
| `gliner25-decide-1b`           | Fastino GLiNER2.5-Decide-1B (Ettin 1B)             |
| `gliner25-multi-decide`        | Fastino GLiNER2.5-multi-Decide (287M, multilingual) |
| `gliformer-large-v1`           | GLiFormer large-v1                                  |
| `laya`                         | Laya (NandhaKishorM/laya, 421M ModernBERT)          |
| `semif`                        | SemIf (Qwen3.5 4B, OpenJev-compatible)              |
| `jevk5`                        | JevK5 (Qwen3.5 4B)                                  |
| `openjev`                      | OpenJev (openjev.com)                               |
| `anyjev`                       | Nokia AnyJev (training-free wrapper, needs a backing LLM) |
| `clm-8b`                       | Contrastive LM CLM-8B open System One model — scores agent actions up to 9× faster than TypeSafe/Jev ([marktechpost](https://www.marktechpost.com/2026/09/23/contrastive-lm-releases-clm-8b-an-open-system-one-model-that-scores-agent-actions-up-to-9x-faster-than-jev/amp/)). Closed-vocab System One contract. |
| `typesafe-jev`                 | TypeSafe/Jev — publish-only fallback to paper numbers |

#### General small encoders (open vocab, fast)

| `--model=` flag                | model                                              |
|--------------------------------|----------------------------------------------------|
| `modernbert-base`              | ModernBERT-base (110M, 8K context)                  |
| `modernbert-large`             | ModernBERT-large (395M, 8K context)                 |
| `deberta-v3-base`              | DeBERTa-v3-base (86M)                              |
| `deberta-v3-large`             | DeBERTa-v3-large (435M)                            |
| `distilbert-base`              | DistilBERT-base-uncased (66M)                      |
| `setfit-minilm-l6`             | SetFit/MiniLM-L6-v2 (22M, few-shot classifier)     |

#### Rerankers (decision: is doc relevant?)

| `--model=` flag                | model                                              |
|--------------------------------|----------------------------------------------------|
| `bge-reranker-base`            | BAAI/bge-reranker-base (278M)                      |
| `bge-reranker-large`           | BAAI/bge-reranker-large (560M)                     |
| `mxbai-rerank-base-v2`         | mixedbread-ai/mxbai-rerank-base-v2 (184M)          |
| `mxbai-rerank-large-v2`        | mixedbread-ai/mxbai-rerank-large-v2 (1.5B)         |
| `jina-reranker-base`           | jinaai/jina-reranker-base-en (137M)                |
| `cohere-rerank-3`              | Cohere Rerank 3 (commercial, API)                  |

#### Small / fast generative judges

| `--model=` flag                | model                                              |
|--------------------------------|----------------------------------------------------|
| `smollm2-360m-instruct`        | HuggingFaceTB/SmolLM2-360M-Instruct (360M)         |
| `qwen2.5-0.5b-instruct`        | Qwen/Qwen2.5-0.5B-Instruct (500M)                  |
| `qwen2.5-1.5b-instruct`        | Qwen/Qwen2.5-1.5B-Instruct (1.5B)                  |
| `phi-3.5-mini-instruct`        | microsoft/Phi-3.5-mini-instruct (3.8B)             |
| `gemma-2-2b-it`                | google/gemma-2-2b-it (2B)                          |

### autofold

`autofold_decide` would call `autofold::AutoUnit::distill` on the
same data. autofold lives in a draft worktree
(`ptyktos/drafts/autofold-vs-auto/standalone/autofold-standalone/`)
that vendors its own copies of guardfold / modelfold / hashtrinity —
incompatible with a path-dep from this crate. Run autofold from
inside its own workspace and feed the resulting JSON back in via
`score_capture`. (`compare_backends --backends=autofold-decide`
emits a "must be run inside the autofold workspace" note rather
than failing.)

## Splits

- `splits/fast_decisions/` — schema-compatible with Fastino's
  held-out suite + a synthetic 20-row placeholder.
- `splits/jev_as_judge/` — pointer to the four splits in
  `guardfold/benches/jev-as-judge/`.
- `splits/<category>/` — one directory per family above
  (e.g. `splits/routing/bfcl.test.ndjson`,
  `splits/intent/banking77.test.ndjson`). Populated by
  `data_prep/<category>_<name>.py`.

## Scoring

Closed-form, deterministic, zero model calls:

- **Exact-match accuracy** (the Fast Decisions metric): a prediction
  counts iff the predicted label set equals the gold label set.
  Order doesn't matter; duplicates collapse.
- **Set-F1** as a softer secondary metric.
- **Mean / p50 / p95 latency** (µs per row, single-threaded).
- **REG-4 reservoir** is the baseline column; report explicitly
  states "X beats floor by N pp" or "floor beats X".

## Install / run

```bash
cargo build --release

# Fetch + convert a public benchmark:
python3 data_prep/intent_banking77.py
# -> splits/intent/banking77.test.ndjson

# Closed-form backend against a split:
./target/release/reservoir_baseline \
    --split   splits/intent/banking77.test.ndjson \
    --output  results/banking77.reservoir.json

# Capture a model (one-shot, offline):
python3 captures/capture_gliner25_decide.py \
    --split splits/intent/banking77.test.ndjson \
    --out   captures/banking77.gliner25_decide.jsonl

# Score the capture:
./target/release/score_capture \
    --model     gliner25-decide \
    --capture   captures/banking77.gliner25_decide.jsonl \
    --split     splits/intent/banking77.test.ndjson \
    --output    results/banking77.gliner25_decide.json

# Run all backends on one split and emit a markdown comparison table:
./target/release/compare_backends \
    --split   splits/intent/banking77.test.ndjson \
    --backends reservoir,guardfold-direct,verdict-engine,gliner25-decide \
    --captures-dir captures/ \
    --results-dir  results/ \
    --output  results/banking77.compare.md
```

## Conventions

- Input: NDJSON, one row per decision, UTF-8.
  - Single-label: `{"text": ..., "class": N, "labels": ["name"]}`
  - Multi-label:  `{"text": ..., "labels": ["a", "b"]}`
- Output: NDJSON of scored rows + a sidecar JSON with three columns.
- BLAKE3 lock on the output (one hash per backend per split) for
  regression gating — same pattern as `agent-evals`.

## Tests

```bash
cargo test --release
```

7 tests pass (judge + features). The harness behaviour is pinned:
exact-match / set-F1 / Jaccard / FNV-1a-32 against the published
FNV reference vector.

## Published-leaderboard comparison

`results/published_compare.md` tracks the closed-form backend
numbers against published leaderboards (Banking77, CLINC150,
MMLU-style, BFCL, etc.) per benchmark. Anchors our reservoir /
guardfold / verdict numbers against the published state of the art.

## License

MIT OR Apache-2.0

## Docs

Canonical guides (setup / run / eval / report) live in
[`Ptyktos/superdocuments/docs/`](https://github.com/Ptyktos/superdocuments/tree/main/docs):
- [`SETUP.md`](https://github.com/Ptyktos/superdocuments/blob/main/docs/SETUP.md)
- [`RUN.md`](https://github.com/Ptyktos/superdocuments/blob/main/docs/RUN.md) — `reservoir_baseline` / `guardfold_direct` / `verdict_engine` + `score_capture` are the backends; `compare_backends` orchestrates
- [`EVAL.md`](https://github.com/Ptyktos/superdocuments/blob/main/docs/EVAL.md) — adding a capture script follows the protocol in `captures/README.md`
- [`REPORT.md`](https://github.com/Ptyktos/superdocuments/blob/main/docs/REPORT.md) — three-column shape + BLAKE3 regression gate + published-leaderboard comparison

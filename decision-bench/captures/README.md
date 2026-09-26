# captures/

One-shot Python capture scripts. Each one runs a model on a split and
saves NDJSON of `{text, predicted, confidence, latency_us}` per row.
The Rust `score_capture` bin then reads these and produces the
three-column report.

## Why offline capture

The Rust binary stays model-free — no `reqwest`, no HF tokenizers,
no GPU bindings. The score path is closed-form and deterministic.
Captures are regenerated whenever a model changes; the bench reruns
without re-running the model.

## Adding a new model

```python
# captures/capture_<model>.py
import argparse, json, sys, time

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--split", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", default="<default HF id>")
    args = ap.parse_args()

    # load model once
    from transformers import AutoTokenizer, AutoModel
    tok = AutoTokenizer.from_pretrained(args.model)
    mdl = AutoModel.from_pretrained(args.model)
    # ... wrap in the model's decision API ...

    with open(args.split) as f, open(args.out, "w") as g:
        for line in f:
            row = json.loads(line)
            t0 = time.perf_counter()
            predicted = decide(mdl, tok, row["text"])  # list[str]
            us = int((time.perf_counter() - t0) * 1_000_000)
            g.write(json.dumps({
                "text": row["text"],
                "predicted": predicted,
                "latency_us": us,
            }) + "\n")

if __name__ == "__main__":
    main()
```

Then:

```bash
python3 captures/capture_<model>.py \
    --split splits/fast_decisions/<task>.test.ndjson \
    --out   captures/<task>.<model>.jsonl

cargo run --release --bin score_capture -- \
    --model   <model-name-in-rust> \
    --capture captures/<task>.<model>.jsonl \
    --split   splits/fast_decisions/<task>.test.ndjson \
    --output  results/<task>.<model>.json
```

## Per-model notes

- **`capture_gliner25_decide.py`** — Fastino `fastino/gliner2.5-decide`
  (340M encoder). CPU-friendly.
- **`capture_gliner25_decide_1b.py`** — Fastino `fastino/gliner2.5-decide-1b`
  (Ettin 1B).
- **`capture_gliner25_multi_decide.py`** — Fastino `fastino/gliner2.5-multi-decide`
  (287M, multilingual).
- **`capture_gliformer.py`** — GLiFormer large-v1 single-pass encoder.
- **`capture_jevk5.py`** — JevK5, Qwen3.5 4B decoder. Needs a HF token
  and ~8 GB of RAM.
- **`capture_semif.py`** — `TheoLeeCJ/SemIf-OpenJev` Qwen3.5 4B
  decoder (the OpenJev-compatible open release).
- **`capture_laya.py`** — `NandhaKishorM/laya` (421M ModernBERT).
  Mirrors `guardfold/benches/jev-as-judge/scripts/capture_laya.py`.
- **`capture_openjev.py`** — OpenJev from `openjev.com`. Capture is
  an HTTP call to the OpenJev API; falls back to publishing the
  OpenJev-published per-task numbers if the API isn't reachable.
- **`capture_anyjev.py`** — `nokia-applied-research/AnyJev` wrapper.
  Needs a backing LLM at inference time (Qwen / Llama / etc) — pass
  via `--backing-model`.
- **`capture_clm8b.py`** — Contrastive LM CLM-8B open System One
  model — scores agent actions up to 9× faster than TypeSafe/Jev
  ([marktechpost](https://www.marktechpost.com/2026/09/23/contrastive-lm-releases-clm-8b-an-open-system-one-model-that-scores-agent-actions-up-to-9x-faster-than-jev/amp/)).
  Closed-vocab System One contract: caller hands it the candidate
  action set, model returns calibrated probabilities. Install via
  `pip install contrastive-lm`.
- **`capture_typesafe_jev.py`** — TypeSafe/Jev. Live capture only when
  `TYPESAFE_API_KEY` is set; otherwise writes the paper-published
  per-task numbers from `arXiv:2609.26550 §4 Table 2` as the
  predicted label set.

## Failure mode: dropped Fast Decisions

If a row in the split has no matching row in the capture (e.g., the
capture script timed out, or the model refused), `score_capture` logs
a warning and continues. The aggregate `n` shrinks; the report's
`output_blake3` lock still anchors a regression.

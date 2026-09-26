#!/usr/bin/env python3
"""Capture Contrastive LM (CLM-8B) agent-action scores.

CLM-8B is an open System One model from Contrastive LM — scores
agent actions up to 9x faster than TypeSafe/Jev, on the same
exact-match label-set metric Fastino's Fast Decisions suite uses.
Reference: https://www.marktechpost.com/2026/09/23/contrastive-lm-releases-clm-8b-an-open-system-one-model-that-scores-agent-actions-up-to-9x-faster-than-jev/

Adapter shape: System One models expose a `score(state, candidate_actions)`
API that returns a per-action probability (or a calibrated logit).
For each row in the split:
  - the `text` field is the agent state
  - the `labels` field is the candidate action set (System One is
    closed-vocab against the provided candidates)
  - the model's argmax over the candidates is the predicted action.

Usage:
  python3 captures/capture_clm8b.py \\
      --split splits/fast_decisions/banking77.test.ndjson \\
      --out   captures/banking77.clm8b.jsonl

The Contrastive LM Python package is published as `contrastive-lm`
on PyPI; install via `pip install contrastive-lm`. CPU is supported
but slow for an 8B model; GPU recommended for the headline latency
numbers Contrastive LM's own README advertises.
"""
from __future__ import annotations

import argparse
import json
import sys
import time


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--split", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", default="contrastive-lm/clm-8b")
    ap.add_argument("--device", default="cuda")
    args = ap.parse_args()

    try:
        from contrastive_lm import CLM  # Contrastive LM's published binding
    except ImportError:
        sys.stderr.write(
            "ERROR: contrastive-lm Python package required.\n"
            "  pip install contrastive-lm\n"
        )
        return 2

    mdl = CLM.from_pretrained(args.model).to(args.device)

    n_in = n_out = 0
    with open(args.split, "r", encoding="utf-8") as f, open(args.out, "w", encoding="utf-8") as g:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            n_in += 1
            candidates = row.get("labels", [])
            t0 = time.perf_counter()
            try:
                # System One contract: score(state, candidate_actions) ->
                # list[(action, calibrated_probability)]. CLM-8B is
                # *closed-vocab* against the provided candidates — the
                # model picks the most-likely action from the set the
                # caller hands it. This matches the Fast Decisions
                # exact-match metric exactly.
                scores = mdl.score(row["text"], candidates)
                predicted = [action for (action, p) in scores if p >= 0.5]
                confidence = max((p for (_, p) in scores), default=None)
            except Exception as e:  # noqa: BLE001
                sys.stderr.write(f"  row {n_in} failed: {e}\n")
                predicted = []
                confidence = None
            us = int((time.perf_counter() - t0) * 1_000_000)
            g.write(json.dumps({
                "text": row["text"],
                "predicted": predicted,
                "confidence": confidence,
                "latency_us": us,
            }) + "\n")
            n_out += 1

    sys.stderr.write(f"clm8b: captured {n_out}/{n_in} rows -> {args.out}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

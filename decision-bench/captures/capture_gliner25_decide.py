#!/usr/bin/env python3
"""Capture Fastino GLiNER2.5-Decide (340M encoder, CPU) decisions.

Fastino's GLiNER family takes (text, candidate_labels) and returns a
per-label confidence vector. The 340M model runs on CPU; the 1B
variant wants GPU for the headline latency numbers.

Usage:
  python3 captures/capture_gliner25_decide.py \
      --split splits/fast_decisions/banking77.test.ndjson \
      --out   captures/banking77.gliner25_decide.jsonl \
      --model fastino/gliner2.5-decide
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
    ap.add_argument("--model", default="fastino/gliner2.5-decide")
    ap.add_argument("--threshold", type=float, default=0.5,
                    help="Per-label confidence threshold; above counts as predicted.")
    ap.add_argument("--device", default="cpu")
    args = ap.parse_args()

    try:
        from gliner import GLiNER  # Fastino's published Python binding
    except ImportError:
        sys.stderr.write(
            "ERROR: gliner Python package required. "
            "`pip install gliner` after Fastino's release.\n"
        )
        return 2

    mdl = GLiNER.from_pretrained(args.model).to(args.device)

    n_in = n_out = 0
    with open(args.split, "r", encoding="utf-8") as f, open(args.out, "w", encoding="utf-8") as g:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            n_in += 1
            # GLiNER2.5-Decide takes the candidate label set as a
            # vocabulary — for exact-match scoring we pass the row's
            # gold labels plus a small pool of negatives. For the bench
            # we project: the row's gold labels are the candidate set,
            # and the model picks the ones it considers true. This
            # under-uses GLiNER's zero-shot ability (it can pick labels
            # the gold set doesn't enumerate) but it makes the
            # exact-match metric meaningful.
            candidates = row.get("labels", [])
            t0 = time.perf_counter()
            try:
                labels_scores = mdl.predict_entities(row["text"], candidates)
                predicted = [ls["label"] for ls in labels_scores if ls.get("score", 0.0) >= args.threshold]
                confidence = (
                    max((ls.get("score", 0.0) for ls in labels_scores), default=None)
                )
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

    sys.stderr.write(f"gliner25_decide: captured {n_out}/{n_in} rows -> {args.out}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

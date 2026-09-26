#!/usr/bin/env python3
"""Capture Nokia AnyJev (nokia-applied-research/AnyJev) decisions.

AnyJev is a training-free layer that turns any open LLM into a
calibrated decision model. It needs a *backing* LLM at inference
time (Qwen / Llama / Mistral / etc). Pass via --backing-model.

Usage:
  python3 captures/capture_anyjev.py \
      --split splits/fast_decisions/banking77.test.ndjson \
      --out   captures/banking77.anyjev.jsonl \
      --backing-model Qwen/Qwen2.5-7B-Instruct

Reference: https://github.com/nokia-applied-research/AnyJev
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
    ap.add_argument("--anyjev", default="nokia-applied-research/AnyJev")
    ap.add_argument("--backing-model", default="Qwen/Qwen2.5-7B-Instruct")
    ap.add_argument("--device", default="cuda")
    args = ap.parse_args()

    try:
        from anyjev import AnyJev  # Nokia's published Python binding
    except ImportError:
        sys.stderr.write(
            "ERROR: anyjev Python package required.\n"
            "  pip install git+https://github.com/nokia-applied-research/AnyJev\n"
        )
        return 2

    aj = AnyJev.from_pretrained(args.anyjev, backing_model=args.backing_model)
    aj.to(args.device)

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
                result = aj.decide(row["text"], candidates=candidates)
                # AnyJev returns a list of (label, calibrated_probability)
                # tuples — calibrated because AnyJev's training-free
                # layer normalises whatever the backing LLM emits.
                predicted = [label for (label, p) in result if p >= 0.5]
                confidence = max((p for (_, p) in result), default=None)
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

    sys.stderr.write(f"anyjev: captured {n_out}/{n_in} rows -> {args.out}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

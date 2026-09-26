#!/usr/bin/env python3
"""Capture SemIf (TheoLeeCJ/SemIf-OpenJev, Qwen3.5-4B decoder) decisions.

SemIf is the OpenJev-compatible open release of Fast Decisions' #3
model (56.4% average per Fastino's table). It's a Qwen3.5 4B decoder —
needs ~8 GB of RAM, GPU recommended.

Usage:
  python3 captures/capture_semif.py \
      --split splits/fast_decisions/banking77.test.ndjson \
      --out   captures/banking77.semif.jsonl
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
    ap.add_argument("--model", default="TheoLeeCJ/SemIf-OpenJev")
    ap.add_argument("--device", default="cuda")
    args = ap.parse_args()

    try:
        import torch
        from transformers import AutoModelForCausalLM, AutoTokenizer
    except ImportError:
        sys.stderr.write(
            "ERROR: torch + transformers required.\n"
        )
        return 2

    tok = AutoTokenizer.from_pretrained(args.model)
    mdl = AutoModelForCausalLM.from_pretrained(
        args.model, torch_dtype=torch.float16
    ).to(args.device).eval()

    n_in = n_out = 0
    with open(args.split, "r", encoding="utf-8") as f, open(args.out, "w", encoding="utf-8") as g:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            n_in += 1
            candidates = row.get("labels", [])
            prompt = _semif_prompt(row["text"], candidates)
            t0 = time.perf_counter()
            try:
                inputs = tok(prompt, return_tensors="pt").to(args.device)
                with torch.no_grad():
                    out = mdl.generate(**inputs, max_new_tokens=64, do_sample=False)
                text = tok.decode(out[0][inputs.input_ids.shape[1]:], skip_special_tokens=True)
                predicted = _parse_semif_output(text, candidates)
                confidence = None  # decoder doesn't emit a calibrated score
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

    sys.stderr.write(f"semif: captured {n_out}/{n_in} rows -> {args.out}\n")
    return 0


def _semif_prompt(text: str, candidates: list[str]) -> str:
    return (
        "Decide which of the following labels apply to the text.\n"
        f"Candidates: {', '.join(candidates) or '(none)'}\n"
        f"Text: {text}\n"
        "Answer with a comma-separated subset of the candidates. "
        "If none apply, answer 'none'."
    )


def _parse_semif_output(text: str, candidates: list[str]) -> list[str]:
    text = text.strip().lower()
    if text in ("", "none", "no labels"):
        return []
    chosen = [c for c in candidates if c.lower() in text]
    return chosen or ([text] if text else [])


if __name__ == "__main__":
    sys.exit(main())

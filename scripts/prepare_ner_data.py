#!/usr/bin/env python3
"""
Prepare instruction-following NER training data from PIIBench raw datasets.

Reads:
  ~/Workspace/pii-bench/pii_datasets/ai4privacy_400k/train.jsonl
  ~/Workspace/pii-bench/pii_datasets/gretel_finance/train.jsonl
  ~/Workspace/pii-bench/pii_datasets/nvidia_nemotron/train.jsonl

Writes:
  ~/Workspace/pii-bench/data/ner_train.jsonl  (~50 000 rows)
  ~/Workspace/pii-bench/data/ner_val.jsonl    (~5 000 rows)

Each output row is a single "text" field containing the full prompt+completion
concatenation that SFTTrainer expects, matching the build_ner_prompt() template
in crates/pii-core/src/ner_song.rs.
"""

import ast
import json
import os
import random
import sys
from pathlib import Path

BENCH_DIR = Path.home() / "Workspace/pii-bench"
OUT_DIR   = BENCH_DIR / "data"
MAX_TEXT  = 512   # matches MAX_DECODE=512 in ner_song.rs
VAL_FRAC  = 0.09  # ~9% → gives 5k val when total ~55k

random.seed(42)

# ── Entity type normalisation ────────────────────────────────────────────────

def norm_ai4privacy(label: str) -> str | None:
    return {
        "EMAIL":             "EMAIL",
        "CREDITCARDNUMBER":  "CREDIT_CARD",
        "SOCIALNUM":         "SSN",
        "TELEPHONENUM":      "PHONE_NUMBER",
        "PASSWORD":          "CREDENTIAL",
        "IBAN":              "IBAN",
        "IPADDRESS":         "IP_ADDRESS",
        "GIVENNAME":         "PERSON",
        "SURNAME":           "PERSON",
        "FULLNAME":          "PERSON",
        "STREET":            "ADDRESS",
        "BUILDINGNUM":       "ADDRESS",
        "CITY":              "ADDRESS",
        "COUNTY":            "ADDRESS",
        "STATE":             "ADDRESS",
        "ZIPCODE":           "ADDRESS",
        "COUNTRY":           "ADDRESS",
        "ACCOUNTNUM":        "ACCOUNT_NUMBER",
        "IDCARDNUM":         "NATIONAL_ID",
        "DRIVERLICENSENUM":  "DRIVER_LICENSE",
    }.get(label.upper())


def norm_gretel(label: str) -> str | None:
    return {
        "email":                    "EMAIL",
        "credit_card_number":       "CREDIT_CARD",
        "credit_card":              "CREDIT_CARD",
        "ssn":                      "SSN",
        "iban":                     "IBAN",
        "bban":                     "IBAN",
        "ipv4":                     "IP_ADDRESS",
        "ipv6":                     "IP_ADDRESS",
        "ip_address":               "IP_ADDRESS",
        "phone_number":             "PHONE_NUMBER",
        "phone":                    "PHONE_NUMBER",
        "password":                 "CREDENTIAL",
        "api_key":                  "API_KEY",
        "name":                     "PERSON",
        "first_name":               "PERSON",
        "last_name":                "PERSON",
        "street_address":           "ADDRESS",
        "company":                  "ORG",
        "company_name":             "ORG",
        "swift_bic_code":           "IBAN",
        "bank_routing_number":      "ACCOUNT_NUMBER",
        "passport_number":          "NATIONAL_ID",
        "driver_license_number":    "DRIVER_LICENSE",
        "date_of_birth":            "DATE_OF_BIRTH",
    }.get(label.lower())


def norm_nvidia(label: str) -> str | None:
    # nvidia labels are already lowercase snakecase, same mapping as gretel
    return norm_gretel(label)


# ── Prompt template (must match build_ner_prompt in ner_song.rs) ─────────────
# SmolLM2-Instruct uses ChatML. The training example includes the completion
# followed by <|im_end|> so the model learns to terminate with EOS.

_ENTITY_TYPES = "PERSON|EMAIL|ADDRESS|ORG|PHONE_NUMBER|CREDIT_CARD|SSN|IP_ADDRESS"

def build_prompt(text: str) -> str:
    schema = (
        '{"entities":[{"text":"...","entity_type":"'
        + _ENTITY_TYPES
        + '","start":N,"end":N}]}'
    )
    return (
        "<|im_start|>system\n"
        "You are a PII extraction assistant. Output only valid JSON.<|im_end|>\n"
        "<|im_start|>user\n"
        "Extract all PII entities. Output ONLY JSON:" + schema + "\n\n"
        "Text: " + text + "<|im_end|>\n"
        "<|im_start|>assistant\n"
    )

def make_record(text: str, entities: list[dict]) -> dict | None:
    text = text[:MAX_TEXT]
    # re-clip entities that now fall outside the truncated text
    clipped = []
    for e in entities:
        s, end = e["start"], e["end"]
        if s >= len(text):
            continue
        end = min(end, len(text))
        clipped.append({"text": text[s:end], "entity_type": e["entity_type"],
                         "start": s, "end": end})
    if not clipped:
        return None
    prompt = build_prompt(text)
    completion = json.dumps({"entities": clipped}, ensure_ascii=False) + "<|im_end|>"
    return {"text": prompt + completion}


# ── Dataset loaders ──────────────────────────────────────────────────────────

def load_ai4privacy(limit: int) -> list[dict]:
    path = BENCH_DIR / "pii_datasets/ai4privacy_400k/train.jsonl"
    rows, seen = [], 0
    with open(path) as f:
        for line in f:
            if len(rows) >= limit:
                break
            seen += 1
            d = json.loads(line)
            text = d.get("source_text", "")
            mask = d.get("privacy_mask", [])
            if not mask:
                continue
            entities = []
            for span in mask:
                canon = norm_ai4privacy(span.get("label", ""))
                if canon is None:
                    continue
                s, e = span.get("start", 0), span.get("end", 0)
                if s < e <= len(text):
                    entities.append({"entity_type": canon, "start": s, "end": e})
            rec = make_record(text, entities)
            if rec:
                rows.append(rec)
    print(f"  ai4privacy: {seen} scanned → {len(rows)} records")
    return rows


def load_gretel(limit: int) -> list[dict]:
    path = BENCH_DIR / "pii_datasets/gretel_finance/train.jsonl"
    rows, seen = [], 0
    with open(path) as f:
        for line in f:
            if len(rows) >= limit:
                break
            seen += 1
            d = json.loads(line)
            text = d.get("generated_text", "")
            raw_spans = d.get("pii_spans", "[]")
            try:
                spans = json.loads(raw_spans) if isinstance(raw_spans, str) else raw_spans
            except json.JSONDecodeError:
                continue
            entities = []
            for span in spans:
                canon = norm_gretel(span.get("label", ""))
                if canon is None:
                    continue
                s, e = span.get("start", 0), span.get("end", 0)
                if s < e <= len(text):
                    entities.append({"entity_type": canon, "start": s, "end": e})
            rec = make_record(text, entities)
            if rec:
                rows.append(rec)
    print(f"  gretel:     {seen} scanned → {len(rows)} records")
    return rows


def load_nvidia(limit: int) -> list[dict]:
    path = BENCH_DIR / "pii_datasets/nvidia_nemotron/train.jsonl"
    rows, seen = [], 0
    with open(path) as f:
        for line in f:
            if len(rows) >= limit:
                break
            seen += 1
            d = json.loads(line)
            text = d.get("text", "")
            raw_spans = d.get("spans", "[]")
            try:
                spans = ast.literal_eval(raw_spans) if isinstance(raw_spans, str) else raw_spans
            except (ValueError, SyntaxError):
                continue
            entities = []
            for span in spans:
                canon = norm_nvidia(span.get("label", ""))
                if canon is None:
                    continue
                s, e = span.get("start", 0), span.get("end", 0)
                if s < e <= len(text):
                    entities.append({"entity_type": canon, "start": s, "end": e})
            rec = make_record(text, entities)
            if rec:
                rows.append(rec)
    print(f"  nvidia:     {seen} scanned → {len(rows)} records")
    return rows


# ── Main ─────────────────────────────────────────────────────────────────────

def main():
    OUT_DIR.mkdir(exist_ok=True)

    print("Loading datasets...")
    rows = []
    rows.extend(load_ai4privacy(20_000))
    rows.extend(load_gretel(20_000))
    rows.extend(load_nvidia(20_000))

    random.shuffle(rows)
    n_val   = int(len(rows) * VAL_FRAC)
    val     = rows[:n_val]
    train   = rows[n_val:]

    train_path = OUT_DIR / "ner_train.jsonl"
    val_path   = OUT_DIR / "ner_val.jsonl"

    with open(train_path, "w") as f:
        for r in train:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    with open(val_path, "w") as f:
        for r in val:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    print(f"\nWrote {len(train):,} train → {train_path}")
    print(f"Wrote {len(val):,}   val   → {val_path}")

    # Entity type distribution
    from collections import Counter
    counts: Counter = Counter()
    ASST_SEP = "<|im_start|>assistant\n"
    for r in rows:
        parts = r["text"].split(ASST_SEP, 1)
        if len(parts) < 2:
            continue
        completion = parts[1].removesuffix("<|im_end|>")
        try:
            obj = json.loads(completion)
        except json.JSONDecodeError:
            continue
        for e in obj.get("entities", []):
            counts[e["entity_type"]] += 1
    print("\nEntity type distribution:")
    for t, n in counts.most_common(25):
        print(f"  {t:<20} {n:>8,}")


if __name__ == "__main__":
    main()

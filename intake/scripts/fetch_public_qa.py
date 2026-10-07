"""Fetch the public QA sets the intake task asks about, with hash + size + licence notes.

We pin every URL we hit, verify with sha256 when the loader provides one, and
record byte-size + content-type. No code from the downloaded archives is run.
"""
import json
import os
import hashlib
import sys
import tempfile
from pathlib import Path
import httpx

OUT = Path("intake/downloads")
OUT.mkdir(parents=True, exist_ok=True)

# (label, url, expected sha256 or None, notes)
TARGETS = [
    # Bundled by exa-labs/benchmarks' loaders (pinned revisions)
    (
        "frames",
        "https://huggingface.co/datasets/google/frames-benchmark/resolve/58d9fb6330f3ab1316d1eca12e5e8ef23dcc22ef/test.tsv",
        None,
        "HF dataset google/frames-benchmark; test.tsv at pinned revision; loader row-count=824; licence: CC-BY-4.0 per HF dataset card",
    ),
    (
        "dsqa",
        "https://huggingface.co/datasets/google/deepsearchqa/resolve/b2623f8653065c2672de6d941fc5434cd652376c/DSQA-full.csv",
        None,
        "HF dataset google/deepsearchqa; loader row-count=900; licence: per HF card",
    ),
    (
        "widesearch-queries",
        "https://huggingface.co/datasets/ByteDance-Seed/WideSearch/resolve/6531a7e5b497d44c8912407e0cb3dc95bd98cc09/widesearch.jsonl",
        None,
        "HF ByteDance-Seed/WideSearch queries; 200 rows; MIT per upstream",
    ),
    (
        "browsecomp",
        "https://openaipublic.blob.core.windows.net/simple-evals/browse_comp_test_set.csv",
        "7b24471cd5b3eb2a46830a14802b5c029ea62f488ff75a0f88af7923d1454abf",
        "OpenAI simple-evals blob; 1266 rows; loader verifies sha256; licence: per OpenAI terms; XOR-encrypted with canary",
    ),
    # The public QA sets we need to record locations for (loader not bundled)
    (
        "hotpotqa-distractor",
        "http://curtis.ml.cmu.edu/datasets/hotpot/hotpot_dev_distractor_v1.json",
        None,
        "CMU HotpotQA distractor dev set; licence: CC-BY-SA-4.0; 7,405 questions; multi-hop Wikipedia",
    ),
    (
        "hotpotqa-fullwiki",
        "http://curtis.ml.cmu.edu/datasets/hotpot/hotpot_dev_fullwiki_v1.json",
        None,
        "CMU HotpotQA fullwiki dev set; licence: CC-BY-SA-4.0",
    ),
    (
        "2wikimultihopqa",
        "https://github.com/Alab-NII/2wikimultihop/raw/main/data/id_answer.json",
        None,
        "2WikiMultihopQA; licence: Apache-2.0 per repo",
    ),
    (
        "musique-ans",
        "https://github.com/StonyBrookNLP/musique/raw/main/ans_v1.0/dev.jsonl",
        None,
        "MuSiQue answer dev set; licence: CC-BY-SA-4.0; 2,417 questions",
    ),
    (
        "simpleqa",
        "https://openaipublic.blob.core.windows.net/simple-evals/simple_qa_test_set.csv",
        None,
        "OpenAI SimpleQA; licence: MIT per HF card; 4,326 questions",
    ),
    (
        "sealqa",
        "https://huggingface.co/datasets/vtllms/sealqa/resolve/main/README.md",
        None,
        "SealQA repo README; full benchmark gated; licence: per paper (arXiv 2506.01062)",
    ),
    (
        "blur",
        "https://github.com/open-compass/BLUR/commits/main",
        None,
        "BLUR benchmark at open-compass; 573 validated; 350 public; arXiv 2503.19193",
    ),
]

results = []
for label, url, expected_sha, note in TARGETS:
    rec = {"label": label, "url": url, "note": note}
    if expected_sha:
        rec["expected_sha256"] = expected_sha
    out = OUT / f"{label}.partial"
    try:
        with httpx.stream("GET", url, follow_redirects=True, timeout=60.0) as response:
            response.raise_for_status()
            total = 0
            sha = hashlib.sha256()
            with out.open("wb") as fh:
                for chunk in response.iter_bytes():
                    fh.write(chunk)
                    sha.update(chunk)
                    total += len(chunk)
                    if total > 200_000_000:  # 200 MB cap, then bail
                        rec["truncated"] = True
                        break
            rec["bytes"] = total
            rec["actual_sha256"] = sha.hexdigest()
            if expected_sha and sha.hexdigest() != expected_sha:
                rec["sha256_match"] = False
            else:
                rec["sha256_match"] = True
            # rename to .ok only if no errors
            if not rec.get("truncated"):
                out.rename(OUT / f"{label}.ok")
    except Exception as e:
        rec["error"] = repr(e)[:300]
    results.append(rec)

print(json.dumps(results, indent=2))

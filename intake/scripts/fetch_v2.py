"""V2 fetch using the discovered correct URLs."""
import json
import hashlib
import os
from pathlib import Path
import httpx

OUT = Path("intake/downloads")
OUT.mkdir(parents=True, exist_ok=True)

# Correct URLs found via discovery
TARGETS = [
    (
        "hotpotqa-distractor",
        "https://huggingface.co/datasets/hotpot_qa/resolve/main/distractor/validation-00000-of-00001.parquet",
        None,
        "HF hotpot_qa/distractor/validation parquet; licence: CC-BY-SA-4.0; 7,405 distractor dev questions (multi-hop, 10 paragraphs each)",
    ),
    (
        "hotpotqa-fullwiki",
        "https://huggingface.co/datasets/hotpot_qa/resolve/main/fullwiki/validation-00000-of-00001.parquet",
        None,
        "HF hotpot_qa/fullwiki/validation parquet; licence: CC-BY-SA-4.0; fullwiki dev split",
    ),
    (
        "2wiki-readme",
        "https://raw.githubusercontent.com/Alab-NII/2wikimultihop/main/README.md",
        None,
        "2WikiMultihopQA README; data hosted on Dropbox (gated); licence: Apache-2.0 per repo",
    ),
    (
        "musique-readme",
        "https://raw.githubusercontent.com/StonyBrookNLP/musique/main/README.md",
        None,
        "MuSiQue README; data hosted on Google Drive; licence: CC BY 4.0 per repo",
    ),
    (
        "musique-download",
        "https://raw.githubusercontent.com/StonyBrookNLP/musique/main/download_data.sh",
        None,
        "MuSiQue download_data.sh; reveals the Google Drive file id (1tGdADlNjWFaHLeZZGShh2IRcpO6Lv24h)",
    ),
    # Try BLUR on open-compass
    (
        "blur-readme",
        "https://raw.githubusercontent.com/open-compass/BLUR/main/README.md",
        None,
        "BLUR README; arXiv 2503.19193",
    ),
]

results = []
for label, url, expected_sha, note in TARGETS:
    rec = {"label": label, "url": url, "note": note}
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
                    if total > 200_000_000:
                        rec["truncated"] = True
                        break
            rec["bytes"] = total
            rec["actual_sha256"] = sha.hexdigest()
            if not rec.get("truncated"):
                out.rename(OUT / f"{label}.ok")
    except Exception as e:
        rec["error"] = repr(e)[:300]
    results.append(rec)

print(json.dumps(results, indent=2))

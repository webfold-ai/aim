"""Find correct URLs for the public QA sets where the original guess 404'd."""
import httpx
import json
from pathlib import Path

# Try to find the right download locations
candidates = {
    "hotpotqa": [
        "http://curtis.ml.cmu.edu/datasets/hotpot/hotpot_dev_distractor_v1.json",
        "https://hotpotqa-dataset.s3-us-west-2.amazonaws.com/hotpot_dev_distractor_v1.json",
        "https://huggingface.co/datasets/hotpot_qa/resolve/main/hotpot_dev_distractor_v1.json",
        "https://rajpurkar.github.io/SQuAD-explorer/",
    ],
    "2wiki": [
        "https://github.com/Alab-NII/2wikimultihop",
        "https://github.com/Alab-NII/2wikimultihop/raw/main/README.md",
    ],
    "musique": [
        "https://github.com/StonyBrookNLP/musique",
        "https://github.com/StonyBrookNLP/musique/raw/main/README.md",
        "https://huggingface.co/datasets/dgmcs/musique",
    ],
    "blur": [
        "https://github.com/YiCheng98/BLUR",
        "https://github.com/YiCheng98/BLUR/raw/main/README.md",
    ],
}

results = {}
for label, urls in candidates.items():
    results[label] = []
    for u in urls:
        try:
            r = httpx.head(u, follow_redirects=True, timeout=15)
            results[label].append({"url": u, "status": r.status_code, "len": r.headers.get("content-length")})
        except Exception as e:
            results[label].append({"url": u, "error": repr(e)[:200]})

print(json.dumps(results, indent=2))

"""B1 verification: count rows in each Exa dataset using the repo's own loaders."""
import json
import sys
import os
from pathlib import Path

exa_bench_root = Path("exa-benchmarks").resolve()
sys.path.insert(0, str(exa_bench_root))

# Bypass the LLM harness dependencies; we only want the loaders
from data import loaders

counts = {}
revisions = {}

# Bundled local datasets
for ds in ["people", "company", "publication", "webcode-rag", "webcode-highlights", "webcode-contents", "webcode-e2e"]:
    try:
        rows = loaders.load_rows(ds)
        counts[ds] = len(rows)
        revisions[ds] = loaders.local_revision(ds)
    except Exception as e:
        counts[ds] = f"ERROR: {e}"

# Webcode tracks
for ds in ["webcode-rag", "webcode-highlights"]:
    try:
        tasks = loaders.load_local(ds)
        counts[f"{ds}-tasks"] = len(tasks)
    except Exception as e:
        counts[f"{ds}-tasks"] = f"ERROR: {e}"

# Per-track counts for company and publication
for ds, key in [("company", "track"), ("publication", "track")]:
    tracks = {}
    try:
        rows = loaders.load_rows(ds)
        for row in rows:
            t = row.get(key) or row.get("track") or "untagged"
            tracks[t] = tracks.get(t, 0) + 1
        counts[f"{ds}-by-track"] = tracks
    except Exception as e:
        counts[f"{ds}-by-track"] = f"ERROR: {e}"

# Upstream pinned sources (these require network to fetch)
upstream = {
    "frames": ("load_frames", "FRAMES_ROW_COUNT"),
    "dsqa": ("load_dsqa", "DSQA_ROW_COUNT"),
    "widesearch": ("load_widesearch", "WIDESEARCH_ROW_COUNT"),
}
for name, (fn_name, const) in upstream.items():
    expected = getattr(loaders, const)
    counts[f"{name}-expected"] = expected

# BrowseComp needs decryption; skip the actual decryption but report expected
counts["browsecomp-expected"] = loaders.BROWSECOMP_ROW_COUNT

print(json.dumps({"counts": counts, "revisions": revisions}, indent=2))

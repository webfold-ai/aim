#!/usr/bin/env python3
"""Pools the per-launch cells of one campaign into one result per cell.

Every launch writes its own JSON under `raw/<date>/<cell>/<backend>.json`, holding the individual
observations of that cell. This pools the launches of a cell across rounds, fills in the baseline
the number is read against, and writes `results/<workload>/<date>/<cell>.json` in the schema the
campaign reports.

Pooling the observations rather than averaging the per-launch means is deliberate: a launch that
was unusually slow should pull the cell's mean down, not be averaged away by the launches around
it.

Usage: finalize.py <raw-root> <date> <results-root> [baseline-backend]
"""

import json
import math
import os
import sys
from collections import defaultdict


def pooled(samples):
    if not samples:
        return {"min": None, "mean": None, "median": None, "p95": None, "p99": None,
                "max": None, "stddev": None, "n": 0}
    ordered = sorted(samples)
    n = len(ordered)
    mean = sum(ordered) / n
    variance = sum((value - mean) ** 2 for value in ordered) / (n - 1) if n > 1 else 0.0

    def percentile(p):
        rank = math.ceil(p * n)
        return ordered[min(max(rank - 1, 0), n - 1)]

    return {
        "min": ordered[0],
        "mean": mean,
        "median": percentile(0.5),
        "p95": percentile(0.95),
        "p99": percentile(0.99),
        "max": ordered[-1],
        "stddev": math.sqrt(variance),
        "n": n,
    }


def main():
    raw_root, date, results_root = sys.argv[1], sys.argv[2], sys.argv[3]
    baseline_backend = sys.argv[4] if len(sys.argv) > 4 else "rocksdb"

    # cell label -> backend -> list of launch documents
    cells = defaultdict(lambda: defaultdict(list))
    date_dir = os.path.join(raw_root, date)
    for label in sorted(os.listdir(date_dir)):
        label_dir = os.path.join(date_dir, label)
        if not os.path.isdir(label_dir):
            continue
        for backend in sorted(os.listdir(label_dir)):
            if not backend.endswith(".json"):
                continue
            with open(os.path.join(label_dir, backend)) as handle:
                cells[label][backend[: -len(".json")]].append(json.load(handle))

    written = []
    for label, per_backend in sorted(cells.items()):
        workload = next(iter(per_backend.values()))[0]["scenario"]["workload"]

        # The baseline this cell's numbers are read against, on the same metric and unit.
        baseline = None
        for backend, docs in per_backend.items():
            if backend != baseline_backend:
                continue
            samples = [value for doc in docs for value in doc["summary"].get("samples", [])]
            if samples:
                baseline = pooled(samples)
            break

        for backend, docs in sorted(per_backend.items()):
            samples = [value for doc in docs for value in doc["summary"].get("samples", [])]
            summary = dict(docs[0]["summary"])
            summary.update(pooled(samples))
            summary.pop("samples", None)

            extras = []
            for doc in docs:
                for extra in doc.get("extras", []):
                    extras.append(extra)

            competing = None
            if baseline and baseline["mean"]:
                competing = {
                    "backend": baseline_backend,
                    "metric": summary.get("kind"),
                    "unit": summary.get("unit"),
                    "value": baseline["mean"],
                    "relative": summary["mean"] / baseline["mean"],
                    "note": (
                        f"{baseline['n']} baseline observations on the same data, "
                        f"pooled over the same launches of this cell"
                    ),
                }

            out_dir = os.path.join(results_root, workload, date)
            os.makedirs(out_dir, exist_ok=True)
            out_path = os.path.join(out_dir, f"{label}__{backend}.json")

            document = {
                "manifest": docs[0]["manifest"],
                "scenario": dict(docs[0]["scenario"], name=label, backend=backend,
                                 launches=len(docs)),
                "summary": summary,
                "primary_metric": docs[0].get("primary_metric"),
                "extras": extras,
                "facts": docs[0].get("facts", {}),
                "checks": [check for doc in docs for check in doc.get("checks", [])],
                "competing_log": competing,
                "schema_version": docs[0].get("schema_version", 1),
            }
            with open(out_path, "w") as handle:
                json.dump(document, handle, indent=2, sort_keys=False)
                handle.write("\n")
            written.append(out_path)

    print("\n".join(written))
    print(f"{len(written)} result files written")


if __name__ == "__main__":
    main()
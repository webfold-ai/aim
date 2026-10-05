import json, glob, os
cells = {}
for f in sorted(glob.glob("results/*/2026-10-05/*.json")):
    d = json.load(open(f))
    sc = d["scenario"]
    label = sc["name"]
    backend = sc["backend"]
    base = label[: -len("__" + backend)] if label.endswith("__" + backend) else label
    cells.setdefault((sc["workload"], base), {})[backend] = d

order = ["point_get", "range_scan", "small_txn", "depot_commit", "depot_read",
         "contended_counter", "reopen"]
print("| workload | cell | backend | mean | p99 | n | peak RSS | disk | vs RocksDB | checks |")
print("|---|---|---|---|---|---|---|---|---|---|")
for workload in order:
    keys = sorted(k for k in cells if k[0] == workload)
    for _, base in keys:
        per = cells[(workload, base)]
        rock = per.get("rocksdb")
        for backend in ["rocksdb", "postgres", "sangstore"]:
            d = per.get(backend)
            if not d:
                continue
            s = d["summary"]; fa = d["facts"]
            unit = s["unit"]
            mean = s["mean"]
            def fmt(v):
                if v is None: return "n/a"
                if unit in ("ms/commit", "s/reopen"): return "%.3f" % v
                if abs(v) >= 1000: return "%.0f" % v
                if abs(v) >= 1: return "%.1f" % v
                return "%.4g" % v
            rel = ""
            if backend != "rocksdb" and rock:
                r = d.get("competing_log")
                if r and r.get("value"):
                    ratio = r["relative"]
                    if ratio is None:
                        rel = "n/a"
                    elif ratio >= 1:
                        # `relative` is mine / baseline. Whether being above it is good depends
                        # on whether the metric is a duration or a rate.
                        rel = "%.1fx slower" % ratio if unit.startswith(("ns", "us", "ms", "s/")) else "%.1fx faster" % ratio
                    else:
                        rel = "%.1fx faster" % (1 / ratio) if unit.startswith(("ns", "us", "ms", "s/")) else "%.1fx slower" % (1 / ratio)
            checks = "PASS" if all(c["passed"] for c in d["checks"]) else "FAIL: " + "; ".join(
                c["name"] for c in d["checks"] if not c["passed"])
            rss = fa.get("peak_rss_bytes")
            disk = fa.get("disk_bytes")
            print("| %s | `%s` | %s | %s %s | %s | %d | %s | %s | %s | %s |" % (
                workload, base, backend, fmt(mean), unit, fmt(s["p99"]), s["n"],
                "%.0f MB" % (rss/1e6) if rss else "n/a",
                "%.0f MB" % (disk/1e6) if disk else "n/a",
                rel or "baseline", checks))

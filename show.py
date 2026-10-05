import json
d = json.load(open("results/depot_commit/2026-10-04/depot_commit__pages=320__random__rocksdb.json"))
print("MANIFEST:", json.dumps(d["manifest"]))
for p in ["1", "8", "64", "320"]:
    for pay in ["random", "compressible"]:
        x = json.load(open("results/depot_commit/2026-10-04/depot_commit__pages=%s__%s__rocksdb.json" % (p, pay)))
        f = x["facts"]
        print("pages=%3s %-12s rows=%4d chunks=%3d pidx=%3d segs=%s blob=%8d ratio=%.4f" % (
            p, pay, f["rows_per_commit"], f["delta_chunk_rows_per_commit"],
            f["pidx_rows_per_commit"], f["segments_per_commit"],
            f["delta_blob_bytes_per_commit"], f["ltx_compression_ratio"]))

import json, glob
files = sorted(glob.glob("results/*/2026-10-05/*.json"))
fails = []
for f in files:
    d = json.load(open(f))
    bad = [c["name"] for c in d["checks"] if not c["passed"]]
    if bad:
        fails.append((d["scenario"]["name"], bad))
print("cells:", len(files), " backends:", sorted({json.load(open(f))["scenario"]["backend"] for f in files}))
print("failed checks:", len(fails))
for n, b in fails:
    print("  FAIL", n, "->", b)

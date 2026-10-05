import json
L = lambda f: json.load(open("logs/" + f))
print("falsification: same face handlers, identical bytes, only Versioned's writer lock differs")
print("{:>7s} | {:>10s} {:>10s} | {:>10s} {:>10s} | {:>8s}".format(
    "clients", "lock ops/s", "lock p99", "nolock ops/s", "nolock p99", "speedup"))
for n in (1, 4, 8, 16, 32):
    a, b = L("x-lock-%d.json" % n), L("x-nolock-%d.json" % n)
    ao, bo = a["ops_per_second"], b["ops_per_second"]
    print("{:>7d} | {:>10.1f} {:>10.1f} | {:>10.1f} {:>10.1f} | {:>7.2f}x".format(
        n, ao, a["per_op_ms"]["put"]["p99"], bo, b["per_op_ms"]["put"]["p99"], bo / ao))
print()
print("speedup = nolock / lock at the same client count (>1 means the lock was the bottleneck)")

import json
L = lambda f: json.load(open("logs/" + f))
print("scaling: 20 PUT+GET+DELETE per client, 256 KiB, SigV4-signed, independent client PROCESSES")
hdr = ("clients", "face ops/s", "face PUTp99", "face scale",
       "rustfs ops/s", "rustfs PUTp99", "rustfs scale", "ratio")
print("{:>7s} | {:>10s} {:>11s} {:>10s} | {:>11s} {:>12s} {:>11s} | {:>6s}".format(*hdr))
base_f = base_r = None
for n in (1, 4, 8, 16, 32):
    f, r = L("scale-face-%d.json" % n), L("scale-rustfs-%d.json" % n)
    fo, ro = f["ops_per_second"], r["ops_per_second"]
    if base_f is None:
        base_f, base_r = fo, ro
    print("{:>7d} | {:>10.1f} {:>11.1f} {:>9.2f}x | {:>11.1f} {:>12.1f} {:>10.2f}x | {:>5.2f}x".format(
        n, fo, f["per_op_ms"]["put"]["p99"], fo / base_f,
        ro, r["per_op_ms"]["put"]["p99"], ro / base_r, ro / fo))
print()
print("scale column = throughput relative to that same store at 1 client")

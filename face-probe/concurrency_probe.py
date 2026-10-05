#!/usr/bin/env python3
"""Concurrency / throughput probe — Rivet fork task s3 (RESULT.md section 10).

RESULT.md section 7 closed with two honest gaps: "no speed numbers" anywhere in the report, and
"concurrency is covered only at the unit level ... behaviour under contention (tail latency, writer
throughput, the `serialize` lock's queueing) is unmeasured". This closes both, and it is deliberately
NOT a benchmark of anything Rivet published:

  * The sangdb face cannot be driven by `aws-sdk-s3` at all (RESULT.md 5b), so an SDK-based
    throughput number is impossible for it. To compare the two stores on the SAME work, this probe
    speaks raw HTTP to both: identical request shape, identical bytes, identical key names. What it
    measures is the *object-store backend* under a fixed client, not S3-API throughput. The face's
    numbers are therefore an upper bound on what the face could ever do, and its responses are
    NDJSON, which no S3 client would accept -- that protocol tax is in RESULT.md section 6, not here.
  * All numbers are DEBUG builds on a shared, 100%-full box. They are quality-of-comparison only:
    face-vs-rustfs on the same box, same run, same data. They are NOT release numbers and are not
    comparable to anything published.

Usage: concurrency_probe.py <host:port> <label> <threads> <ops_per_thread> <object_bytes> <out.json> [access_key secret_key]

If credentials are given, every request is SigV4-signed. That is required for a FAIR comparison:
rustfs correctly rejects unsigned requests with 403 (measured -- an unsigned first attempt at this
probe failed 8/8 threads), while the sangdb face has no auth gate on its bare router. Signing both
sides identically means the difference in the numbers is the store, not the auth. Signing costs a
few microseconds per request, paid equally by both.
"""
import datetime
import os
import hashlib
import hmac
import http.client
import json
import statistics
import sys
import threading
import time

HOST, PORT, LABEL, THREADS, OPS, SIZE, OUT = (None, None, None, None, None, None, None)
PAYLOAD = b""
DISTINCT = False
SIZE = 0
results = {"put": [], "get": [], "delete": []}
lock = threading.Lock()
AK = SK = None
REGION = "us-east-1"
SERVICE = "s3"


def _sign_key(secret, date_stamp):
    k = ("AWS4" + secret).encode()
    for msg in (date_stamp, REGION, SERVICE, "aws4_request"):
        k = hmac.new(k, msg.encode("utf-8"), hashlib.sha256).digest()
    return k


def sigv4(method, path, headers, body):
    """AWS SigV4 for S3. Signs host, x-amz-content-sha256, x-amz-date and content-type."""
    now = datetime.datetime.now(datetime.timezone.utc)
    amz_date = now.strftime("%Y%m%dT%H%M%SZ")
    date_stamp = now.strftime("%Y%m%d")
    payload_hash = hashlib.sha256(body).hexdigest()
    headers["x-amz-date"] = amz_date
    headers["x-amz-content-sha256"] = payload_hash
    # S3 requires EVERY x-amz-* header to be covered by the signature. Measured: rustfs rejects
    # an otherwise-correct signature with 403 "There were headers present in the request which
    # were not signed" when `x-amz-user-agent` is left out, so sign the whole x-amz-* set.
    signed = sorted(
        k for k in headers
        if k.startswith("x-amz-") or k in ("host", "content-type")
    )
    signed.append("host")
    signed = sorted(set(signed))
    canonical_headers = "".join(f"{k}:{headers.get(k, '').strip()}\n" for k in signed)
    signed_headers = ";".join(signed)
    canonical_request = "\n".join(
        [method, path, "", canonical_headers, signed_headers, payload_hash]
    )
    scope = f"{date_stamp}/{REGION}/{SERVICE}/aws4_request"
    string_to_sign = "\n".join(
        [
            "AWS4-HMAC-SHA256",
            amz_date,
            scope,
            hashlib.sha256(canonical_request.encode("utf-8")).hexdigest(),
        ]
    )
    signature = hmac.new(
        _sign_key(SK, date_stamp), string_to_sign.encode("utf-8"), hashlib.sha256
    ).hexdigest()
    headers["authorization"] = (
        f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, "
        f"SignedHeaders={signed_headers}, Signature={signature}"
    )
    return headers


def call(method, path, body=b"", timeout=300):
    conn = http.client.HTTPConnection(HOST, PORT, timeout=timeout)
    try:
        headers = {
            "host": f"{HOST}:{PORT}",
            "content-length": str(len(body)),
            "x-amz-user-agent": "rivet-s3-task/concurrency-probe",
        }
        if body:
            headers["content-type"] = "application/octet-stream"
        if AK:
            sigv4(method, path, headers, body)
        t0 = time.perf_counter()
        conn.request(method, path, body=body, headers=headers)
        r = conn.getresponse()
        r.read()
        dt = (time.perf_counter() - t0) * 1000.0
        return dt, r.status
    finally:
        conn.close()


# --distinct: vary the payload per object. WITHOUT it every object in a run has identical bytes,
# so lorelake's content addressing dedupes them to ONE chunk on disk and seal_to_dir writes no
# chunk bytes at all -- which measures only the index rewrite and hides the chunk write, i.e.
# reports the most flattering possible durability cost (RESULT.md section 12).
def payload_for(key):
    if not DISTINCT:
        return PAYLOAD
    seed = 0
    for ch in key:
        seed = (seed * 131 + ord(ch)) & 0xFFFFFFFF
    return bytes(((i * 7 + 13 + seed) * 2654435761) % 256 for i in range(SIZE))


def worker(tid):
    local = {"put": [], "get": [], "delete": []}
    for i in range(int(OPS)):
        key = f"/bench/{LABEL}-t{tid}-{i}"
        dt, st = call("PUT", key, payload_for(key))
        assert st == 200, f"PUT {key} -> {st}"
        local["put"].append(dt)
        dt, st = call("GET", key)
        assert st == 200, f"GET {key} -> {st}"
        local["get"].append(dt)
        dt, st = call("DELETE", key)
        assert st in (200, 204), f"DELETE {key} -> {st}"
        local["delete"].append(dt)
    with lock:
        for k in local:
            results[k].extend(local[k])


def pct(xs, p):
    if not xs:
        return None
    s = sorted(xs)
    return round(s[min(len(s) - 1, int(len(s) * p / 100))], 2)


def parse_args():
    """Set every module global from argv. Called by ALL three entry paths.

    The worker path needs this too: without it HOST/PORT/AK/SK stayed None and every worker died
    on the first request, which surfaced as workers_reporting: 0 rather than as an obvious crash.
    """
    global HOST, PORT, LABEL, THREADS, OPS, SIZE, OUT, AK, SK, DISTINCT, PAYLOAD
    HOST, PORT = sys.argv[1].split(":")
    PORT = int(PORT)
    LABEL, THREADS, OPS, SIZE, OUT = sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), sys.argv[6]
    # Credentials are whatever two non-flag args follow position 6, AFTER removing the --worker
    # pair (whose value is a bare integer and would otherwise be mistaken for the access key --
    # which silently sent UNSIGNED clients to rustfs, and the face accepted them because it has no
    # gate, quietly making the two halves of the comparison differently authenticated).
    tail = list(sys.argv[7:])
    if "--worker" in tail:
        i = tail.index("--worker")
        del tail[i:i + 2]
    tail = [a for a in tail if not a.startswith("--")]
    if len(tail) >= 2:
        AK, SK = tail[0], tail[1]
    DISTINCT = "--distinct" in sys.argv
    # Deterministic pseudo-random bytes: same payload for every store, so the comparison is on
    # identical data (COMMON.md evidence rule: a baseline on the same data).
    PAYLOAD = bytes(((i * 7 + 13) * 2654435761) % 256 for i in range(SIZE))


def main():
    parse_args()
    wall0 = time.perf_counter()
    ts = [threading.Thread(target=worker, args=(t,)) for t in range(THREADS)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    wall = time.perf_counter() - wall0

    total_ops = len(results["put"]) + len(results["get"]) + len(results["delete"])
    out = {
        "label": LABEL,
        "endpoint": f"{HOST}:{PORT}",
        "threads": THREADS,
        "ops_per_thread": OPS,
        "object_bytes": SIZE,
        "sigv4": bool(AK),
        "distinct_payloads": DISTINCT,
        "wall_seconds": round(wall, 3),
        "total_ops": total_ops,
        "ops_per_second": round(total_ops / wall, 1),
        "bytes_written": len(results["put"]) * SIZE,
        "write_MiB_per_s": round(len(results["put"]) * SIZE / wall / (1024 * 1024), 2),
        "per_op_ms": {
            k: {
                "n": len(v),
                "mean": round(statistics.mean(v), 2) if v else None,
                "p50": pct(v, 50), "p90": pct(v, 90), "p99": pct(v, 99),
                "max": round(max(v), 2) if v else None,
            }
            for k, v in results.items()
        },
    }
    print(json.dumps(out, indent=2))
    with open(OUT, "w") as f:
        f.write(json.dumps(out) + "\n")


def worker_main():
    """One independent client process. Writes its own summary; the parent merges."""
    results = {"put": [], "get": [], "delete": []}
    payload_seed = SEED_BASE

    def payload_for(key):
        if not DISTINCT:
            return PAYLOAD
        seed = payload_seed
        for ch in key:
            seed = (seed * 131 + ord(ch)) & 0xFFFFFFFF
        return bytes(((i * 7 + 13 + seed) * 2654435761) % 256 for i in range(SIZE))

    def one(key):
        body = payload_for(key)
        dt, st = call("PUT", key, body)
        assert st == 200, f"PUT {key} -> {st}"
        results["put"].append(dt)
        dt, st = call("GET", key)
        assert st == 200, f"GET {key} -> {st}"
        results["get"].append(dt)
        dt, st = call("DELETE", key)
        assert st in (200, 204), f"DELETE {key} -> {st}"
        results["delete"].append(dt)

    t0 = time.perf_counter()
    for i in range(int(OPS)):
        one(f"/bench/{LABEL}-w{WORKER_ID}-{i}")
    wall = time.perf_counter() - t0
    with open(f"{OUT}.worker{WORKER_ID}", "w") as f:
        json.dump({"worker": WORKER_ID, "wall": wall, "lat": results}, f)


def parent_main():
    """Fork N single-threaded client processes over the SAME wall-clock window and merge.

    This removes the GIL confound flagged in RESULT.md section 7: N python THREADS share one
    interpreter, N processes do not.
    """
    import subprocess
    t0 = time.perf_counter()
    procs = []
    for w in range(PROCS):
        # The child writes f"{OUT}.worker{w}"; pass OUT unchanged so the parent can find it.
        cmd = [sys.executable, __file__, f"{HOST}:{PORT}", LABEL, "1", str(OPS), str(SIZE),
               OUT, "--worker", str(w)]
        if AK:
            cmd += [AK, SK]
        if DISTINCT:
            cmd.append("--distinct")
        procs.append(subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE))
    errs = []
    for p in procs:
        _, e = p.communicate()
        if p.returncode != 0:
            errs.append(e.decode("utf-8", "replace")[-400:])
    wall = time.perf_counter() - t0

    merged = {"put": [], "get": [], "delete": []}
    workers = 0
    for w in range(PROCS):
        path = f"{OUT}.worker{w}"
        if not os.path.exists(path):
            continue
        workers += 1
        with open(path) as f:
            d = json.load(f)
        for k in merged:
            merged[k].extend(d["lat"][k])

    total_ops = sum(len(v) for v in merged.values())
    out = {
        "label": LABEL, "endpoint": f"{HOST}:{PORT}",
        "clients": PROCS, "client_kind": "processes (GIL not shared)", "workers_reporting": workers,
        "ops_per_client": OPS, "object_bytes": SIZE, "sigv4": bool(AK),
        "distinct_payloads": DISTINCT,
        "wall_seconds": round(wall, 3), "total_ops": total_ops,
        "ops_per_second": round(total_ops / wall, 1) if wall else None,
        "write_MiB_per_s": round(len(merged["put"]) * SIZE / wall / (1024 * 1024), 2) if wall else None,
        "per_op_ms": {
            k: {"n": len(v), "mean": round(statistics.mean(v), 2) if v else None,
                "p50": pct(v, 50), "p90": pct(v, 90), "p99": pct(v, 99),
                "max": round(max(v), 2) if v else None}
            for k, v in merged.items()
        },
    }
    if errs:
        out["worker_errors"] = errs
    print(json.dumps(out, indent=2))
    with open(OUT, "w") as f:
        f.write(json.dumps(out) + "\n")


if __name__ == "__main__":
    if "--worker" in sys.argv:
        parse_args()
        WORKER_ID = int(sys.argv[sys.argv.index("--worker") + 1])
        SEED_BASE = 1 + WORKER_ID * 7919      # distinct payloads must differ per client
        worker_main()
    elif "--procs" in sys.argv:
        parse_args()
        PROCS = int(sys.argv[sys.argv.index("--procs") + 1])
        parent_main()
    else:
        main()
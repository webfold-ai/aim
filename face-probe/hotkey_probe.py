#!/usr/bin/env python3
"""Hot-key contention probe — Rivet fork task s3, RESULT.md section 14.

RESULT.md sections 7 and 10d both end with the same admission: every concurrency number in this
report used PER-THREAD KEYS, so contention on a single key — where real S3 workloads actually live —
was never measured. This closes it, and it is the one probe here that asks a LINEARIZABILITY
question rather than a throughput one.

Invariant tested, single key, K clients:
  READ-YOUR-WRITES. After a client's own PUT has returned 200, a GET it issues afterwards must
  return either that exact payload or a NEWER one. Returning an older version, a 404, or a body
  that is not any payload any client ever wrote (a torn or mixed read) is a violation.

Three failure classes are counted separately because they mean different things:
  torn        - body matches NONE of the written payloads: corruption, the worst outcome
  lost_404    - GET after our own successful PUT returns 404: an acknowledged write vanished
  stale       - GET returns a payload OLDER than the one we just wrote: our write was lost or
                the read is not ordered after it

The probe also deliberately makes every payload DISTINCT, so a "success" cannot be an accident of
content addressing (the trap caught in section 12b).

Usage: hotkey_probe.py <host:port> <label> <clients> <rounds> <key_count> <payload_bytes> [ak sk] <out.json>
"""
import importlib.util
import http.client
import json
import sys
import threading
import time

spec = importlib.util.spec_from_file_location("cp", "/root/rivet-s3/face-probe-concurrency_probe.py")
cp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cp)

HOST, PORT = sys.argv[1].split(":")[0], int(sys.argv[1].split(":")[1])
LABEL = sys.argv[2]
CLIENTS, ROUNDS, KEYS, SIZE = int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), int(sys.argv[6])
AK = SK = None
if len(sys.argv) >= 10:
    AK, SK = sys.argv[8], sys.argv[9]
OUT = sys.argv[7] if not AK else sys.argv[7]
cp.HOST, cp.PORT, cp.AK, cp.SK = HOST, PORT, AK, SK

# Every payload is distinct AND self-identifying: a reader can tell which (client, round) wrote it.
PAYLOADS = {}
for c in range(CLIENTS):
    for r in range(ROUNDS):
        tag = f"c{c:02d}r{r:04d}".encode()
        body = tag + b"." * max(0, SIZE - len(tag))
        PAYLOADS[(c, r)] = body[:SIZE]
WRITTEN = {}          # payload -> monotonic write order, for the staleness check
order_lock = threading.Lock()
clock = [0]
violations = {"torn": 0, "lost_404": 0, "stale": 0, "ok": 0, "monotonic": 0}
put_failed = [0]
vlock = threading.Lock()
op_latency = {"put": [], "get": []}


def call(method, key, body=b""):
    headers = {"host": f"{HOST}:{PORT}", "content-length": str(len(body)),
               "x-amz-user-agent": "rivet-s3-task/hotkey-probe"}
    if body:
        headers["content-type"] = "application/octet-stream"
    if AK:                      # the face has no auth gate; rustfs requires SigV4
        cp.sigv4(method, key, headers, body)
    conn = http.client.HTTPConnection(HOST, PORT, timeout=120)
    try:
        conn.request(method, key, body=body, headers=headers)
        r = conn.getresponse()
        return r.status, r.read()
    finally:
        conn.close()


def worker(cid):
    # MONOTONIC READS: a client's own successful reads of a key must never go backwards. Unlike
    # the "stale" counter above -- which is NOT a sound violation detector, see the note in
    # worker() -- this one is sound: if this client read payload P on round r and later reads
    # payload Q with a lower write order, the store moved backwards for THIS reader, whatever any
    # other client did in between.
    last_seen = {}
    for r in range(ROUNDS):
        key = f"/hot/key-{r % KEYS}"
        mine = PAYLOADS[(cid, r)]
        # REGISTER BEFORE THE PUT, not after. Registering after produced a false positive: a
        # concurrent client's PUT could return 200 and be read by someone else BEFORE that client
        # got around to adding its payload to WRITTEN, so a perfectly good read scored as "torn".
        # The first run of this probe reported 8.75% torn reads on the face and 16.56% on rustfs --
        # and rustfs is the reference store, which is what exposed it as an artifact rather than a
        # finding. Pre-registering cannot create false negatives: a payload that is in WRITTEN but
        # never actually written cannot be returned by any store.
        with order_lock:
            clock[0] += 1
            mine_order = clock[0]
            WRITTEN[mine] = mine_order
        t0 = time.perf_counter()
        st, _ = call("PUT", key, mine)
        dt_put = (time.perf_counter() - t0) * 1000.0
        if st != 200:
            with vlock:
                put_failed[0] += 1
            continue
        t1 = time.perf_counter()
        st, data = call("GET", key)
        dt_get = (time.perf_counter() - t1) * 1000.0
        # NOTE ON "stale": comparing the read payload's write order against MY write order is NOT a
        # sound linearizability check under concurrency. If a slower client's PUT lands after mine,
        # its payload carries a LOWER write order than mine simply because it registered earlier --
        # so a perfectly legal read of its write scores as "stale". It is reported for completeness
        # and must not be read as a violation count; `monotonic` below is the sound signal.
        outcome = None
        if st == 404:
            outcome = "lost_404"
        elif data not in WRITTEN:
            outcome = "torn"
        elif WRITTEN[data] < mine_order:
            outcome = "stale"
        else:
            outcome = "ok"
        mono = None
        if st == 200 and data in WRITTEN:
            seen = WRITTEN[data]
            prev = last_seen.get(key)
            if prev is not None and seen < prev:
                mono = True
            last_seen[key] = seen if prev is None else max(prev, seen)
        with vlock:
            violations[outcome] += 1
            if mono:
                violations["monotonic"] += 1
            op_latency["put"].append(dt_put)
            op_latency["get"].append(dt_get)


def main():
    wall0 = time.perf_counter()
    threads = [threading.Thread(target=worker, args=(c,)) for c in range(CLIENTS)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    wall = time.perf_counter() - wall0

    checked = sum(violations.values())
    out = {
        "label": LABEL, "endpoint": f"{HOST}:{PORT}", "clients": CLIENTS, "rounds_per_client": ROUNDS,
        "hot_keys": KEYS, "payload_bytes": SIZE, "distinct_payloads": len(PAYLOADS),
        "read_your_writes_checked": checked, "wall_seconds": round(wall, 3),
        "put_failed": put_failed[0],
        "violations": {k: violations[k] for k in ("torn", "lost_404", "stale", "monotonic")},
        "note_stale": ("`stale` is NOT a sound violation detector under concurrent overwrite and "
                       "must not be read as one; `monotonic` is the sound signal. See RESULT.md 14c."),
        "ok": violations["ok"],
        "violation_rate_pct": round(100.0 * sum(violations[k] for k in ("torn", "lost_404", "stale")) / checked, 2) if checked else None,
        "median_ms": {
            op: round(sorted(v)[len(v) // 2], 2) if v else None for op, v in op_latency.items()
        },
    }
    print(json.dumps(out, indent=2))
    with open(OUT, "w") as f:
        f.write(json.dumps(out) + "\n")


if __name__ == "__main__":
    main()
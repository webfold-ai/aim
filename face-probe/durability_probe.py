#!/usr/bin/env python3
"""Durability probe, phase 1 (Rivet fork task s3, RESULT.md section 11).

sangdb-core DOES have a write-side persistence path -- `seal_to_dir`/`seal` at lib.rs:6903/994, a
git-like layout (chunks/<aa>/<rest>, manifests, refs, notes). The S3 face never calls it: its seven
handlers touch only `commit`, `delete_ref`, `resolve_ref`, `checkout` and `get_version`, and its own
`lake_from_dir(dir)` helper only *reads* a `.seed` via `open_seed` -- it never seals one, so even that
restore path has nothing to restore.

This probe measures the consequence against BOTH stores on the same object, so the claim is a
comparison and not an assertion: write, read back in the same process; the caller then kills the
store outright (SIGKILL for the face, `docker stop` for rustfs), restarts the *same* store, and runs
this script again with --after to read the same key.

Usage: durability_probe.py <host:port> <label> <access_key> <secret_key> <out.json> [--after]
"""
import importlib.util
import http.client
import json
import sys

spec = importlib.util.spec_from_file_location("cp", "/root/rivet-s3/face-probe-concurrency_probe.py")
cp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cp)

HOST, PORT = sys.argv[1].split(":")[0], int(sys.argv[1].split(":")[1])
LABEL, AK, SK, OUT = sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]
AFTER = "--after" in sys.argv
cp.HOST, cp.PORT, cp.AK, cp.SK = HOST, PORT, AK, SK

KEY = "/durability/probe-key"
PAYLOAD = b"the quick brown fox jumps over the lazy dog" * 512  # ~22 KB of identifiable bytes


def call(method, path, body=b""):
    headers = {"host": f"{HOST}:{PORT}", "content-length": str(len(body)),
               "x-amz-user-agent": "rivet-s3-task/durability-probe"}
    if body:
        headers["content-type"] = "application/octet-stream"
    cp.sigv4(method, path, headers, body)
    conn = http.client.HTTPConnection(HOST, PORT, timeout=60)
    try:
        conn.request(method, path, body=body, headers=headers)
        r = conn.getresponse()
        return r.status, r.read()
    finally:
        conn.close()


def show(tag, st, data):
    if data == PAYLOAD:
        ok = "bytes-match"
    elif data:
        ok = f"{len(data)}B head={data[:48]!r}"
    else:
        ok = "empty"
    print(f"  {tag:<28} status={st} body={ok}")
    return {"step": tag, "status": st, "body_len": len(data), "bytes_match": data == PAYLOAD}


records = []
if AFTER:
    print(f"[{LABEL}] AFTER restart:")
    records.append(show("GET (after restart)", *call("GET", KEY)))
else:
    print(f"[{LABEL}] BEFORE kill:")
    records.append(show("PUT", *call("PUT", KEY, PAYLOAD)))
    records.append(show("GET (same process)", *call("GET", KEY)))

out = {"label": LABEL, "endpoint": f"{HOST}:{PORT}", "key": KEY, "payload_bytes": len(PAYLOAD),
       "phase": "after_restart" if AFTER else "before_kill", "records": records}
with open(OUT, "w") as f:
    json.dump(out, f, indent=2)
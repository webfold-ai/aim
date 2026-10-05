#!/bin/bash
# Dumps every key/value pair of a RocksDB-backed engine database as hex, using the
# engine's own `udb` CLI. The engine must NOT be running (RocksDB takes an exclusive
# LOCK), so this is used between start/stop cycles.
#
# `-d 20` matters: `ls` defaults to max_depth=1 and silently hides deeper
# (tuple-packed) keys, which is most of the Gasoline key space.
#
# Usage: dump-db.sh <db-path> <out-file>
set -uo pipefail

DB=$1
OUT=$2
ENGINE=${ENGINE:-/root/rivet-p0/target/debug/rivet-engine}

RIVET__AUTH__ADMIN_TOKEN=default \
RIVET__TELEMETRY__ENABLED=false \
RIVET__FILE_SYSTEM__PATH="$DB" \
RUST_LOG=error \
"$ENGINE" udb -q "ls / -s list --prefer-bytes -d 20" 2>"$OUT.stderr" > "$OUT.raw"

python3 - "$OUT.raw" "$OUT" <<'PY'
import sys

src, dst = sys.argv[1], sys.argv[2]
entries = []
key = None
value = ""
with open(src) as handle:
    for line in handle:
        stripped = line.strip()
        if stripped.startswith("/"):
            if key is not None:
                entries.append((key, value))
            body = stripped[1:]
            head, sep, tail = body.partition(" = ")
            key = head
            value = tail if sep else ""
        elif key is not None:
            # continuation of a wrapped value
            value += stripped
if key is not None:
    entries.append((key, value))

with open(dst, "w") as handle:
    for key, value in entries:
        handle.write(f"{key}|{value}\n")
print(f"dumped {len(entries)} keys -> {dst}")
PY

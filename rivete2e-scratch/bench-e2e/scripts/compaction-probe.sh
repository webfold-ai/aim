#!/bin/bash
# Compaction / write-amplification probe on the RocksDB driver.
#
# The `sqlite_compaction_*` families in depot/src/metrics.rs are not exported on
# /metrics at this commit (verified: no such series exists in a scrape), and the
# driver builds RocksDB with a 256 MiB write buffer and no statistics collector,
# so the only compaction counters available without a rebuild are the periodic
# "Compaction Stats" tables and the flush counters RocksDB writes into its own
# LOG. This script samples those while a commit soak runs, which answers two
# questions directly: how much data the write path has to produce before the
# first fold happens, and how much of the write volume is memtable flush.
#
# Usage: compaction-probe.sh <run-dir> <chunks> <commits-per-chunk> <rows-per-commit>
set -uo pipefail

RUN=${1:?run dir}
CHUNKS=${2:-20}
REPS=${3:-300}
ROWS=${4:-100}
API=${API:-http://127.0.0.1:6420}
TOKEN=default
HARNESS=${HARNESS:-/root/rivet-p0/target/debug/bench-harness}
CSV="$RUN/compaction-probe.csv"

mkdir -p "$RUN"

# Latest "Compaction Stats" block across the current and rotated LOGs.
# Emits: l0_files l0_size flush_gb compaction_write_gb compaction_read_gb blob_files
rocksdb_stats() {
	python3 - "$RUN/db" <<'PY'
import glob, os, re, sys

best = None
for path in sorted(glob.glob(os.path.join(sys.argv[1], "LOG*")), key=os.path.getmtime):
    try:
        text = open(path, errors="replace").read()
    except OSError:
        continue
    if "Cumulative compaction" not in text:
        continue
    best = text
if best is None:
    print("? ? 0 0 0 0")
    raise SystemExit

def last(pattern, default="0"):
    matches = re.findall(pattern, best)
    return matches[-1] if matches else default

l0 = re.search(r"^  L0 +(\d+/\d+) +([0-9.]+ [KMG]B)", best, re.M)
flush = last(r"Flush\(GB\): cumulative ([0-9.]+),")
compact = last(r"Cumulative compaction: ([0-9.]+) GB write, [0-9.]+ MB/s write, ([0-9.]+) GB read")
write_gb, read_gb = (compact.split() if compact else ["0", "0"])
blob = last(r"Blob file count: ([0-9]+),")
print(l0.group(1) if l0 else "?",
      l0.group(2) if l0 else "?",
      flush, write_gb, read_gb, blob)
PY
}

sst_inventory() {
	local total files
	total=$(du -sb "$RUN/db" 2>/dev/null | cut -f1)
	files=$(ls "$RUN"/db/*.sst 2>/dev/null | wc -l)
	echo "${total:-0} ${files:-0}"
}

actor_id=""
create_actor() {
	curl -s -X POST "$API/actors?namespace=default" \
		-H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
		-d "{\"name\":\"benchdb\",\"runner_name_selector\":\"default\",\"key\":\"probe-$RANDOM\",\"crash_policy\":\"destroy\"}" \
		| python3 -c 'import sys,json
try: print(json.load(sys.stdin)["actor"]["actor_id"])
except Exception: print("")'
}

echo "elapsed_s,commits,db_bytes,sst_files,l0_files,flush_gb,compaction_write_gb,compaction_read_gb,blob_gb" > "$CSV"
start=$(date +%s)
total=0
for chunk in $(seq 1 "$CHUNKS"); do
	"$HARNESS" commits --rows "$ROWS" --reps "$REPS" --prefix "probe$chunk" > "$RUN/chunk-$chunk.txt" 2>&1
	total=$((total + REPS))
	read -r l0 l0_size flush_gb cw cr blob <<< "$(rocksdb_stats)"
	read -r db_bytes sst_files <<< "$(sst_inventory)"
	echo "$(( $(date +%s) - start )),$total,${db_bytes:-0},${sst_files:-0},${l0:-?},${l0_size:-?},${flush_gb:-0},${cw:-0},${cr:-0},${blob:-0}" >> "$CSV"
	echo "chunk $chunk: commits=$total db=${db_bytes}B sst=$sst_files l0=$l0 ($l0_size) flush=${flush_gb}GB compact_w=${cw}GB"
done
echo "done: $CSV"

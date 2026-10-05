#!/bin/bash
# Compaction / write-amplification soak.
#
# Runs several blocks of commits against one actor on a fresh database and samples
# the observable fold proxies between blocks, so the fold cadence can be read off
# even though the `sqlite_compaction_*` families are not exported on /metrics at
# this pinned commit.
#
# Usage: soak.sh <run-dir> [reps-per-block]
set -uo pipefail

RUN=${1:-/root/rivet-rivete2e/bench-e2e/run-soak}
REPS=${2:-1000}
METRICS_URL=${METRICS_URL:-http://127.0.0.1:6430/metrics}
HARNESS=${HARNESS:-/root/rivet-p0/target/debug/bench-harness}
OUT="$RUN/soak"
mkdir -p "$OUT"

db_bytes() { du -sb "$RUN/db" | cut -f1; }

echo "run=$RUN reps_per_block=$REPS"
db0=$(db_bytes)
echo "db_bytes_start=$db0"
curl -s "$METRICS_URL" > "$OUT/metrics.start"

total_payload=0
total_txn=0
for phase in 1 2 3 4; do
	for rows in 1 10 100; do
		before=$(db_bytes)
		curl -s "$METRICS_URL" > "$OUT/metrics.p${phase}r${rows}.before"
		"$HARNESS" stats-commit --rows "$rows" --reps "$REPS" > "$OUT/p${phase}r${rows}.txt" 2>&1
		curl -s "$METRICS_URL" > "$OUT/metrics.p${phase}r${rows}.after"
		after=$(db_bytes)
		echo "phase=$phase rows=$rows db_growth_bytes=$((after - before))" | tee -a "$OUT/growth.txt"
		tail -2 "$OUT/p${phase}r${rows}.txt"
	done
done

echo "db_bytes_end=$(db_bytes)"
echo "=== per-phase metric deltas (fold proxies)"
for phase in 1 2 3 4; do
	for rows in 1 10 100; do
		echo "--- phase=$phase rows=$rows"
		python3 /root/rivet-rivete2e/bench-e2e/scripts/metrics_diff.py \
			"$OUT/metrics.p${phase}r${rows}.before" "$OUT/metrics.p${phase}r${rows}.after" \
			sqlite_conveyer_pidx_cold_scan_total sqlite_conveyer_get_pages \
			udb_operation_keys udb_operation_bytes \
			| grep -v '_bucket' \
			| grep -E 'clear_range|pidx|pgno_count_sum|returned_bytes_sum|conveyer_commit_(payload|transaction|dirty)|depot_commit' \
			| head -20
	done
done

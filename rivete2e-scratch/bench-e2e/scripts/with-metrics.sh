#!/bin/bash
# Runs one measurement block with Prometheus scrapes on both sides.
#
# Usage: with-metrics.sh <out-prefix> <harness-args...>
set -euo pipefail
OUT=$1
shift
METRICS_URL=${METRICS_URL:-http://127.0.0.1:6430/metrics}
HARNESS=${HARNESS:-/root/rivet-p0/target/debug/bench-harness}
DIR=$(dirname "$OUT")

curl -s "$METRICS_URL" > "$DIR/$(basename "$OUT").before"
"$HARNESS" "$@" > "$OUT" 2>&1
curl -s "$METRICS_URL" > "$DIR/$(basename "$OUT").after"

echo "=== harness output"
cat "$OUT"
echo "=== metric deltas"
python3 /root/rivet-rivete2e/bench-e2e/scripts/metrics_diff.py \
	"$DIR/$(basename "$OUT").before" "$DIR/$(basename "$OUT").after" \
	rivet_sqlite rivet_pegboard rivet_guard rivet_depot rivet_udb

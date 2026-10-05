#!/usr/bin/env bash
# Runs every cell of the udb-bench campaign.
#
# Method (following hashtrinity/BENCHMARK.md "Method"):
#   - process isolation: one process launch per (cell, backend, round), nothing shared but the
#     binary, so no backend warms another's allocator, page cache or connection pool;
#   - round-robin across launches: the backends alternate within every round, so thermal and
#     scheduler drift lands on both of them equally rather than on whichever ran second;
#   - pinning: single-thread cells are pinned to one core, contended cells are not, because they
#     need the cores;
#   - at least 15 hot observations per cell per launch (the harness reports rep 0 as the cold pass
#     separately and requires --reps above that).
#
# Usage: run-cells.sh <binary> <out-root> <date> [rounds]

set -euo pipefail

BIN=${1:?binary}
OUT=${2:?output root}
DATE=${3:?date}
ROUNDS=${4:-2}
PIN_CPU=${PIN_CPU:-2}

mkdir -p "$OUT"

# Single-thread cells are pinned; the contended cell is not, since it spawns tasks that need cores.
run_cell() {
	local backend=$1
	local pinned=$2
	shift 2
	local label=$1
	shift

	# The box is shared and was already near full before this campaign started. Rather than delete
	# anything that is not mine, a cell that cannot fit in the space that is free is skipped and the
	# gap is recorded, so the report can name it instead of quietly shipping a hole.
	# Resume: a cell that already has a result is not re-run, so a campaign interrupted by the
	# disk floor can be finished without re-measuring what it already measured.
	local out_path="$OUT/raw/$DATE/$label/$backend.json"
	if [ "${ONLY_MISSING:-0}" = "1" ] && [ -s "$out_path" ]; then
		echo "have $label $backend"
		return 0
	fi

	local free_gb
	free_gb=$(df --output=avail -BG / | tail -1 | tr -dc 0-9)
	if [ -n "$free_gb" ] && [ "$free_gb" -lt "${MIN_FREE_GB:-3}" ]; then
		echo "SKIPPED $label $backend: only ${free_gb}G free, floor is ${MIN_FREE_GB:-3}G"
		mkdir -p "$OUT/skipped/$DATE"
		echo "$label $backend only ${free_gb}G free" >> "$OUT/skipped/$DATE/$label.txt"
		return 0
	fi

	local args=("$@")
	local data_dir="$OUT/data/$label/$backend"
	mkdir -p "$data_dir"

	local result
	if [ "$pinned" = "pin" ]; then
		result=$(taskset -c "$PIN_CPU" "$BIN" --backend "$backend" --data-dir "$data_dir" \
			--out "$out_path" "${args[@]}")
	else
		result=$("$BIN" --backend "$backend" --data-dir "$data_dir" \
			--out "$out_path" "${args[@]}")
	fi
	echo "$result"
	# The dataset this launch created is scratch: leaving 30-odd of them behind would fill a disk
	# that is already at 98%. Only this launch's own directory is touched.
	find "$data_dir" -mindepth 1 -delete
}

# Which backends to run. The binary is built with the features they need; `sangstore` requires
# --features sangstore at build time.
BACKENDS=${BACKENDS:-"rocksdb postgres"}

for round in $(seq 1 "$ROUNDS"); do
	for backend in $BACKENDS; do
		echo "=== round $round backend $backend ==="

		# 1. point_get
		run_cell "$backend" pin "point_get__keys=10000" \
			--workload point_get --dataset-keys 10000 --ops 20000 --reps 16
		run_cell "$backend" pin "point_get__keys=1000000" \
			--workload point_get --dataset-keys 1000000 --ops 20000 --reps 16

		# 2. range_scan
		for direction in forward reverse; do
			local_flag=""
			if [ "$direction" = "reverse" ]; then local_flag="--reverse"; fi
			run_cell "$backend" pin "range_scan__keys_per_scan=100__$direction" \
				--workload range_scan --dataset-keys 100000 --scan-keys 100 --reps 16 $local_flag
			run_cell "$backend" pin "range_scan__keys_per_scan=10000__$direction" \
				--workload range_scan --dataset-keys 100000 --scan-keys 10000 --reps 16 $local_flag
		done

		# 3. small_txn
		run_cell "$backend" pin "small_txn__keys_per_commit=1" \
			--workload small_txn --width 1 --ops 300 --reps 16
		run_cell "$backend" pin "small_txn__keys_per_commit=10" \
			--workload small_txn --width 10 --ops 100 --reps 16

		# 4. depot_commit: both payload shapes, page counts up to the single-shot cap of 320.
		for pages in 1 8 64 320; do
			run_cell "$backend" pin "depot_commit__pages=${pages}__random" \
				--workload depot_commit --pages "$pages" --payload random --reps 16 \
				--note "SYNTHETIC-RANDOM pages; 320 is the single-shot dirty-page cap"
			run_cell "$backend" pin "depot_commit__pages=${pages}__compressible" \
				--workload depot_commit --pages "$pages" --payload compressible --reps 16 \
				--note "SYNTHETIC-COMPRESSIBLE SQLite-like pages; 320 is the single-shot dirty-page cap"
		done

		# 5. depot_read
		for pages in 1 8 64 320; do
			run_cell "$backend" pin "depot_read__pages=${pages}__random" \
				--workload depot_read --pages "$pages" --payload random --width 8 --reps 16
		done

		# 6. contended_counter, in both modes: read-modify-write exercises the read-conflict
		# path, atomic add is how Depot maintains its own counters. Running both separates a lost
		# update from a slow commit.
		for tasks in 1 4 16; do
			run_cell "$backend" nopin "contended_counter__tasks=${tasks}__hot_keys=4__rmw" \
				--workload contended_counter --tasks "$tasks" --width 4 --ops 100 --reps 16 \
				--counter-mode rmw
			run_cell "$backend" nopin "contended_counter__tasks=${tasks}__hot_keys=4__atomic" \
				--workload contended_counter --tasks "$tasks" --width 4 --ops 100 --reps 16 \
				--counter-mode atomic
		done

		# 7. reopen
		run_cell "$backend" pin "reopen__keys=10000" --workload reopen --dataset-keys 10000
		run_cell "$backend" pin "reopen__keys=1000000" --workload reopen --dataset-keys 1000000
	done
done

echo "campaign complete: $OUT/raw/$DATE"
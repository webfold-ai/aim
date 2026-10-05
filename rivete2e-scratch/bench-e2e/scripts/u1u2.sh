#!/bin/bash
# U1 + U2 capture for the rivete2e follow-up task.
#
# Produces:
#   <OUT>/control.{before,after}      metrics around 30 read-only actions
#   <OUT>/commit.{before,after}        metrics around 30 one-row commits
#   <OUT>/dump-*.txt                   hex key|value dumps of the whole DB at each stage
#
# Usage: u1u2.sh <run-dir> <out-dir>
set -uo pipefail

RUN=${1:?run dir}
OUT=${2:?out dir}
METRICS_URL=${METRICS_URL:-http://127.0.0.1:6430/metrics}
API=${API:-http://127.0.0.1:6420}
TOKEN=default
SCRIPTS=/root/rivet-rivete2e/bench-e2e/scripts
HARNESS=${HARNESS:-/root/rivet-p0/target/debug/bench-harness}

mkdir -p "$OUT"

create_actor() { # name key
	local id
	for attempt in 1 2 3 4 5 6 7 8; do
		id=$(curl -s -X POST "$API/actors?namespace=default" \
			-H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
			-d "{\"name\":\"$1\",\"runner_name_selector\":\"default\",\"key\":\"$2\",\"crash_policy\":\"destroy\"}" \
			| python3 -c 'import sys,json
try:
    print(json.load(sys.stdin)["actor"]["actor_id"])
except Exception:
    print("")')
		[ -n "$id" ] && { echo "$id"; return 0; }
		sleep 1
	done
	echo "could not create actor $1" >&2
	return 1
}

act() { # actor action args_json
	curl -s -o /dev/null -w '' -X POST "$API/gateway/$1/action/$2" \
		-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
		-d "$3"
}

sleep_actor() {
	curl -s -o /dev/null -X POST "$API/actors/$1/sleep?namespace=default" \
		-H "authorization: Bearer $TOKEN" -H "content-type: application/json" -d '{}'
}

wait_sleeping() {
	for _ in $(seq 1 300); do
		sleep 0.1
		local body
		body=$(curl -s "$API/actors?namespace=default&actor_ids=$1&limit=1" -H "authorization: Bearer $TOKEN")
		if python3 -c "
import sys,json
a=json.load(sys.stdin)['actors'][0]
sys.exit(0 if a.get('sleep_ts') and a.get('connectable_ts') is None else 1)
" <<< "$body"; then
			return 0
		fi
	done
	return 1
}

start_stack() {
	bash "$SCRIPTS/start-stack.sh" "$RUN" > /dev/null 2>&1
	for _ in $(seq 1 120); do
		curl -sf "$API/health" > /dev/null && return 0
		sleep 1
	done
	return 1
}

stop_stack() {
	bash "$SCRIPTS/stop-stack.sh" "$RUN" > /dev/null 2>&1
	sleep 2
}

dump() { # tag
	bash "$SCRIPTS/dump-db.sh" "$RUN/db" "$OUT/dump-$1.txt"
}

# ---------------------------------------------------------------- U1.1 counters

echo "== stage 1: counters (needs the engine running)"
stop_stack
start_stack || { echo "engine did not start"; exit 1; }
curl -s -X POST "$API/namespaces" -H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
	-d '{"name":"default","display_name":"Default"}' > /dev/null
sleep 2
DB_ACTOR=$(create_actor benchdb u1-$RANDOM) || exit 1
act "$DB_ACTOR" insertRows '{"args":[{"rows":1}]}'
sleep 1

curl -s "$METRICS_URL" > "$OUT/control.before"
for _ in $(seq 1 30); do act "$DB_ACTOR" countRows '{"args":[]}'; done
curl -s "$METRICS_URL" > "$OUT/control.after"

curl -s "$METRICS_URL" > "$OUT/commit.before"
for _ in $(seq 1 30); do act "$DB_ACTOR" insertRows '{"args":[{"rows":1}]}'; done
curl -s "$METRICS_URL" > "$OUT/commit.after"
echo "counters captured (db actor $DB_ACTOR)"

# ------------------------------------------------- U1.2 + U2 key-level capture

echo "== stage 2: key-level dumps"
stop_stack
dump base                      # empty-ish database, everything the stack created

start_stack || { echo "engine did not start"; exit 1; }
DB_ACTOR=$(create_actor benchdb u1b-$RANDOM) || exit 1
act "$DB_ACTOR" insertRows '{"args":[{"rows":1}]}'
PLAIN_ACTOR=$(create_actor bench u2-$RANDOM) || exit 1
act "$PLAIN_ACTOR" getCount '{"args":[]}'
sleep 1
sleep_actor "$DB_ACTOR";  wait_sleeping "$DB_ACTOR"  && echo "db actor sleeping"
sleep_actor "$PLAIN_ACTOR"; wait_sleeping "$PLAIN_ACTOR" && echo "plain actor sleeping"
stop_stack
dump prepared                 # baseline for the two diffs below

start_stack || { echo "engine did not start"; exit 1; }
act "$DB_ACTOR" countRows '{"args":[]}'    # cold wake, read-only (no commit)
stop_stack
dump wake-only

start_stack || { echo "engine did not start"; exit 1; }
act "$DB_ACTOR" countRows '{"args":[]}'    # cold wake
act "$DB_ACTOR" insertRows '{"args":[{"rows":1}]}'
stop_stack
dump wake-plus-commit

start_stack || { echo "engine did not start"; exit 1; }
act "$PLAIN_ACTOR" getCount '{"args":[]}'  # cold wake of the no-database actor
stop_stack
dump plain-wake

echo "== done; dumps in $OUT"

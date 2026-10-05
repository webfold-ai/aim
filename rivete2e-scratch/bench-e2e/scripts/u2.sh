#!/bin/bash
# U2 capture: rows written during ONE cold wake of the no-database `bench` actor.
#
# Uses a stack that never creates a SQLite actor, so the only Depot-free actor
# traffic is the wake itself. A third stage measures engine-restart noise alone.
#
# Usage: u2.sh <run-dir> <out-dir>
set -uo pipefail
RUN=${1:?run dir}
OUT=${2:?out dir}
API=${API:-http://127.0.0.1:6420}
TOKEN=default
SCRIPTS=/root/rivet-rivete2e/bench-e2e/scripts
mkdir -p "$OUT"

create_actor() {
	local id
	for attempt in 1 2 3 4 5 6 7 8; do
		id=$(curl -s -X POST "$API/actors?namespace=default" \
			-H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
			-d "{\"name\":\"bench\",\"runner_name_selector\":\"default\",\"key\":\"$1\",\"crash_policy\":\"destroy\"}" \
			| python3 -c 'import sys,json
try: print(json.load(sys.stdin)["actor"]["actor_id"])
except Exception: print("")')
		[ -n "$id" ] && { echo "$id"; return 0; }
		sleep 1
	done
	return 1
}

act() {
	curl -s -o /dev/null -X POST "$API/gateway/$1/action/getCount" \
		-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
		-d '{"args":[]}'
}

wait_sleeping() {
	for _ in $(seq 1 300); do
		sleep 0.1
		if curl -s "$API/actors?namespace=default&actor_ids=$1&limit=1" -H "authorization: Bearer $TOKEN" \
			| python3 -c "import sys,json
a=json.load(sys.stdin)['actors'][0]
sys.exit(0 if a.get('sleep_ts') and a.get('connectable_ts') is None else 1)"; then
			return 0
		fi
	done
	return 1
}

start_stack() {
	bash "$SCRIPTS/start-stack.sh" "$RUN" > /dev/null 2>&1
	for _ in $(seq 1 120); do curl -sf "$API/health" > /dev/null && return 0; sleep 1; done
	return 1
}
stop_stack() { bash "$SCRIPTS/stop-stack.sh" "$RUN" > /dev/null 2>&1; sleep 2; }
dump() { bash "$SCRIPTS/dump-db.sh" "$RUN/db" "$OUT/$1"; }

stop_stack
start_stack || { echo "engine did not start"; exit 1; }
curl -s -X POST "$API/namespaces" -H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
	-d '{"name":"default","display_name":"Default"}' > /dev/null
sleep 2
ACTOR=$(create_actor "u2-$RANDOM") || { echo "could not create actor"; exit 1; }
act "$ACTOR"
sleep 1
curl -s -o /dev/null -X POST "$API/actors/$ACTOR/sleep?namespace=default" \
	-H "authorization: Bearer $TOKEN" -H "content-type: application/json" -d '{}'
wait_sleeping "$ACTOR" && echo "actor $ACTOR sleeping"
stop_stack
dump dump-u2-prepared.txt

start_stack || exit 1
act "$ACTOR"           # the single cold wake under measurement
stop_stack
dump dump-u2-wake.txt

start_stack || exit 1
stop_stack             # restart with no actor action: the noise control
dump dump-u2-restart-only.txt

echo "== u2 capture done"

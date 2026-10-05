#!/bin/bash
# Ground truth for one client request to one sleeping actor.
#
# Separates the warm-up request from the measured one (the earlier probe mixed
# them), marks the measurement window in the engine log, and prints the
# ready_wait count/sum explicitly instead of relying on label filters.
#
# Usage: single-wake-truth.sh <run-dir>
set -uo pipefail
RUN=${1:?run dir}
API=${API:-http://127.0.0.1:6420}
METRICS_URL=${METRICS_URL:-http://127.0.0.1:6430/metrics}
TOKEN=default
OUT="$RUN/single-wake-truth"
mkdir -p "$OUT"

read_counter() { # file, series-substring, field
	grep "$2" "$1" | grep -v "_bucket" | awk -v f="$3" '{print $f}' | head -1
}

curl -s -o /dev/null -X POST "$API/namespaces" -H "authorization: Bearer $TOKEN" \
	-H "content-type: application/json" -d '{"name":"default","display_name":"Default"}'

ACTOR=$(curl -s -X POST "$API/actors?namespace=default" \
	-H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
	-d "{\"name\":\"bench\",\"runner_name_selector\":\"default\",\"key\":\"truth-$RANDOM\",\"crash_policy\":\"destroy\"}" \
	| python3 -c 'import sys,json;print(json.load(sys.stdin)["actor"]["actor_id"])')

# warm-up request: actor is freshly created and not connectable yet
curl -s -o /dev/null -X POST "$API/gateway/$ACTOR/action/getCount" \
	-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
	-d '{"args":[]}'
sleep 2

# put it to sleep
curl -s -o /dev/null -X POST "$API/actors/$ACTOR/sleep?namespace=default" \
	-H "authorization: Bearer $TOKEN" -H "content-type: application/json" -d '{}'
for _ in $(seq 1 300); do
	sleep 0.1
	curl -s "$API/actors?namespace=default&actor_ids=$ACTOR&limit=1" -H "authorization: Bearer $TOKEN" \
		| python3 -c "import sys,json
a=json.load(sys.stdin)['actors'][0]
sys.exit(0 if a.get('sleep_ts') and a.get('connectable_ts') is None else 1)" && break
done

# --- measurement window: exactly one client request
curl -s "$METRICS_URL" > "$OUT/before"
echo "=== WINDOW OPEN $(date -u +%FT%N)" >> "$RUN/engine.log"
curl -s -o "$OUT/response.json" \
	-w "action_status=%{http_code} total_s=%{time_total}\n" \
	-X POST "$API/gateway/$ACTOR/action/getCount" \
	-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
	-d '{"args":[]}'
curl -s "$METRICS_URL" > "$OUT/after"
echo "=== WINDOW CLOSE $(date -u +%FT%N)" >> "$RUN/engine.log"

echo "--- ready_wait count/sum before -> after"
for series in ready_wait_duration_count ready_wait_duration_sum; do
	before=$(grep "$series" "$OUT/before" | grep -v "_bucket" | head -1 | awk '{print $NF}')
	after=$(grep "$series" "$OUT/after" | grep -v "_bucket" | head -1 | awk '{print $NF}')
	echo "  $series: ${before:-<absent>} -> ${after:-<absent>}"
done
echo "--- ready_wait series with counts (after):"
grep "ready_wait_duration_count" "$OUT/after" | sed 's/^/  /'
echo "--- other hops (count after):"
grep -E "route_total\{router=\"gateway\"\}|fetch_actor_duration_count|subscribe_duration_count|wake_signal_duration_count" "$OUT/after" | grep -v bucket | sed 's/^/  /'
echo "--- routing/ready-wait debug lines inside the window:"
awk '/=== WINDOW OPEN/{inside=1} inside' "$RUN/engine.log" \
	| grep -E "routing using path-based|waiting for actor to become ready|WINDOW CLOSE" \
	| cut -c1-150 | sed 's/^/  /'

#!/bin/bash
# Single-request probe for the `rivet_guard_route_pegboard_ready_wait_duration`
# labels: sleep one actor, scrape, send exactly one action, scrape.
#
# Usage: ready-wait-probe.sh <run-dir>
set -uo pipefail
RUN=${1:?run dir}
API=${API:-http://127.0.0.1:6420}
METRICS_URL=${METRICS_URL:-http://127.0.0.1:6430/metrics}
TOKEN=default
OUT="$RUN/ready-wait-probe"
mkdir -p "$OUT"

curl -s -o /dev/null -X POST "$API/namespaces" -H "authorization: Bearer $TOKEN" \
	-H "content-type: application/json" -d '{"name":"default","display_name":"Default"}'

ACTOR=$(curl -s -X POST "$API/actors?namespace=default" \
	-H "authorization: Bearer $TOKEN" -H "content-type: application/json" \
	-d "{\"name\":\"bench\",\"runner_name_selector\":\"default\",\"key\":\"probe-$RANDOM\",\"crash_policy\":\"destroy\"}" \
	| python3 -c 'import sys,json;print(json.load(sys.stdin)["actor"]["actor_id"])')
echo "actor $ACTOR"

curl -s -o /dev/null -X POST "$API/gateway/$ACTOR/action/getCount" \
	-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
	-d '{"args":[]}'
sleep 1

curl -s -o /dev/null -X POST "$API/actors/$ACTOR/sleep?namespace=default" \
	-H "authorization: Bearer $TOKEN" -H "content-type: application/json" -d '{}'
for _ in $(seq 1 300); do
	sleep 0.1
	curl -s "$API/actors?namespace=default&actor_ids=$ACTOR&limit=1" -H "authorization: Bearer $TOKEN" \
		| python3 -c "import sys,json
a=json.load(sys.stdin)['actors'][0]
sys.exit(0 if a.get('sleep_ts') and a.get('connectable_ts') is None else 1)" && break
done
echo "actor asleep"

curl -s "$METRICS_URL" > "$OUT/before"
curl -s -o "$OUT/response.json" -w "action_status=%{http_code} total_s=%{time_total}\n" \
	-X POST "$API/gateway/$ACTOR/action/getCount" \
	-H "x-rivet-token: $TOKEN" -H "x-rivet-encoding: json" -H "content-type: application/json" \
	-d '{"args":[]}'
curl -s "$METRICS_URL" > "$OUT/after"

echo "--- every series that changed and mentions ready_wait or route_pegboard"
python3 - "$OUT/before" "$OUT/after" <<'PY'
import re, sys
SERIES = re.compile(r"^([a-zA-Z_:][a-zA-Z0-9_:]*\{[^}]*\}) (.+)$")
def load(path):
    out = {}
    for line in open(path):
        match = SERIES.match(line.strip())
        if match:
            try:
                out[match.group(1)] = float(match.group(2))
            except ValueError:
                pass
    return out
before, after = load(sys.argv[1]), load(sys.argv[2])
for key in sorted(set(before) | set(after)):
    delta = after.get(key, 0.0) - before.get(key, 0.0)
    if abs(delta) > 1e-9 and ("ready_wait" in key or "route_pegboard" in key or "route_total" in key):
        if key.endswith("_bucket") or key.endswith("_sum"):
            continue
        print(f"{delta:>10.4f}  {key}")
PY

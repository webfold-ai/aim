#!/bin/bash
# Starts a single-node Rivet engine (RocksDB file_system database, in-memory pubsub)
# plus the bench actor host. Writes pidfiles under bench-e2e/run/.
#
# Usage: start-stack.sh [run-dir]
#
# RIVET_DB_KIND=postgres switches the engine from the RocksDB file-system driver
# to Postgres; RIVET_DB_URL then carries the connection string (see
# bench-e2e/scripts/postgres-repeat.md).
set -euo pipefail

ROOT=/root/rivet-rivete2e
RUN=${1:-$ROOT/bench-e2e/run}
ENGINE_BIN=${CARGO_TARGET_DIR:-/root/rivet-p0/target}/debug/rivet-engine
GUARD_PORT=${GUARD_PORT:-6420}
API_PEER_PORT=${API_PEER_PORT:-6421}
METRICS_PORT=${METRICS_PORT:-6430}

mkdir -p "$RUN"
DB="$RUN/db"
LOG="$RUN"

if [ ! -x "$ENGINE_BIN" ]; then
	echo "engine binary missing at $ENGINE_BIN" >&2
	exit 1
fi

if [ "${RIVET_DB_KIND:-filesystem}" = "postgres" ]; then
	if [ -z "${RIVET_DB_URL:-}" ]; then
		echo "RIVET_DB_KIND=postgres requires RIVET_DB_URL" >&2
		exit 1
	fi
	DB="postgres://${RIVET_DB_URL}"
	DB_ENV=( "RIVET__POSTGRES__URL=$RIVET_DB_URL" )
else
	DB_ENV=( "RIVET__FILE_SYSTEM__PATH=$DB" )
fi

echo "starting engine (db=$DB guard=$GUARD_PORT metrics=$METRICS_PORT)"
env \
RIVET__AUTH__ADMIN_TOKEN=default \
RIVET__GUARD__HOST=127.0.0.1 \
RIVET__GUARD__PORT=$GUARD_PORT \
RIVET__API_PEER__HOST=127.0.0.1 \
RIVET__API_PEER__PORT=$API_PEER_PORT \
RIVET__METRICS__HOST=127.0.0.1 \
RIVET__METRICS__PORT=$METRICS_PORT \
RIVET__TELEMETRY__ENABLED=false \
"${DB_ENV[@]}" \
RIVET_LOG=info \
RUST_LOG=${RUST_LOG:-info} \
nohup "$ENGINE_BIN" start > "$LOG/engine.log" 2>&1 &
echo $! > "$RUN/engine.pid"

for _ in $(seq 1 120); do
	if curl -sf "http://127.0.0.1:$GUARD_PORT/health" > /dev/null; then
		echo "engine healthy"
		break
	fi
	sleep 1
done

echo "starting bench-runner"
RIVET_ENDPOINT="http://127.0.0.1:$GUARD_PORT" \
RIVET_TOKEN=default \
RIVET_NAMESPACE=default \
RIVET_POOL_NAME=default \
RIVETKIT_ENGINE_SPAWN=never \
RUST_LOG=info \
nohup "${CARGO_TARGET_DIR:-/root/rivet-p0/target}/debug/bench-runner" > "$LOG/runner.log" 2>&1 &
echo $! > "$RUN/runner.pid"

echo "engine pid $(cat "$RUN/engine.pid") runner pid $(cat "$RUN/runner.pid")"

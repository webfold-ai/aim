#!/bin/bash
# Stops only the pids this harness started (bench-e2e/run/*.pid).
set -uo pipefail
RUN=${1:-/root/rivet-rivete2e/bench-e2e/run}
for name in runner engine; do
	pidfile="$RUN/$name.pid"
	[ -f "$pidfile" ] || continue
	pid=$(cat "$pidfile")
	if kill -0 "$pid" 2>/dev/null; then
		kill "$pid"
		echo "stopped $name ($pid)"
	fi
done

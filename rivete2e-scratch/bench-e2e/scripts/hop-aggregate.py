#!/usr/bin/env python3
"""Per-wake guard hop accounting from repeated single-wake probes.

Each probe is tight by construction: one actor, one warm-up request, sleep, then
exactly one measured request between two scrapes. Summing the count and sum
deltas over N repeats gives a per-wake mean for each instrumented hop without the
window contamination that the whole-run metrics blocks suffer.

Usage: hop-aggregate.py <probe-dir> [repeats]
"""
import re
import sys
from collections import defaultdict

SERIES = re.compile(r"^([a-zA-Z_:][a-zA-Z0-9_:]*\{[^}]*\}) (.+)$")
HOPS = [
    "rivet_guard_route_total",
    "rivet_guard_route_pegboard_fetch_actor_duration",
    "rivet_guard_route_pegboard_subscribe_duration",
    "rivet_guard_route_pegboard_wake_signal_duration",
    "rivet_guard_route_pegboard_ready_wait_duration",
    "rivet_guard_route_pegboard_auth_check_duration",
]


def parse(path):
    out = {}
    for line in open(path):
        match = SERIES.match(line.strip())
        if match:
            try:
                out[match.group(1)] = float(match.group(2))
            except ValueError:
                pass
    return out


def main():
    probe_dir = sys.argv[1]
    repeats = int(sys.argv[2]) if len(sys.argv) > 2 else 1

    totals = defaultdict(lambda: defaultdict(float))
    found = 0
    for index in range(repeats):
        before_path = f"{probe_dir}/probe-{index}/before"
        after_path = f"{probe_dir}/probe-{index}/after"
        try:
            before, after = parse(before_path), parse(after_path)
        except OSError:
            continue
        found += 1
        for hop in HOPS:
            for suffix in ("_count", "_sum"):
                delta = 0.0
                for key, value in after.items():
                    if key.startswith(hop + suffix) and "{" in key:
                        delta += value - before.get(key, 0.0)
                totals[hop][suffix] += delta

    if not found:
        print(f"no probe directories under {probe_dir}")
        return

    print(f"probes used: {found}")
    print(f"{'hop':<52}{'count/wake':>12}{'mean ms/wake':>14}")
    for hop in HOPS:
        stats = totals[hop]
        if not stats:
            print(f"{hop:<52}{'(no series)':>12}{'-':>14}")
            continue
        count = stats["_count"]
        per_wake_count = count / found if count else 0.0
        per_wake_ms = (stats["_sum"] / found * 1000.0) if stats["_sum"] else 0.0
        if per_wake_count:
            print(f"{hop:<52}{per_wake_count:>12.2f}{per_wake_ms:>14.3f}")
        else:
            print(f"{hop:<52}{per_wake_count:>12.2f}{'-':>14}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Diffs two Prometheus scrapes of the engine metrics endpoint.

Usage: metrics_diff.py before.txt after.txt [prefix ...]
Prints every series whose value grew, sorted by magnitude.
"""
import re
import sys

SERIES = re.compile(r"^([a-zA-Z_:][a-zA-Z0-9_:]*\{[^}]*\}) (.+)$")


def parse(path):
    out = {}
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            match = SERIES.match(line)
            if not match:
                continue
            key, value = match.group(1), match.group(2)
            try:
                out[key] = float(value)
            except ValueError:
                continue
    return out


def main():
    before = parse(sys.argv[1])
    after = parse(sys.argv[2])
    prefixes = sys.argv[3:]
    rows = []
    for key, now in after.items():
        then = before.get(key, 0.0)
        delta = now - then
        if abs(delta) <= 1e-9:
            continue
        if prefixes and not any(key.startswith(prefix) for prefix in prefixes):
            continue
        rows.append((abs(delta), delta, key))
    for _, delta, key in sorted(rows, reverse=True):
        print(f"{delta:>18.6f}  {key}")


if __name__ == "__main__":
    main()

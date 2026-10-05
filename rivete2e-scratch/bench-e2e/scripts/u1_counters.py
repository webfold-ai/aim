#!/usr/bin/env python3
"""Per-transaction-name UDB counters for one 1-row commit, net of a read-only control.

Reads the four scrapes written by u1u2.sh and prints, per UDB transaction name,
the per-action values with the control block subtracted, so engine background
activity cancels out.

Usage: u1_counters.py <out-dir> [actions-per-block]
"""
import re
import sys
from collections import defaultdict

SERIES = re.compile(r"^([a-zA-Z_:][a-zA-Z0-9_:]*\{[^}]*\}) (.+)$")


def parse(path):
    out = {}
    with open(path) as handle:
        for line in handle:
            match = SERIES.match(line.strip())
            if not match:
                continue
            try:
                out[match.group(1)] = float(match.group(2))
            except ValueError:
                continue
    return out


def label(key):
    match = re.match(r'^([a-zA-Z_:][a-zA-Z0-9_:]*)(\{.*\})?$', key)
    name = match.group(1) if match else key
    labels = match.group(2) or "{}"
    return name, labels


def deltas(before, after):
    return {k: v - before.get(k, 0.0) for k, v in after.items()}


def main():
    out_dir = sys.argv[1]
    n = float(sys.argv[2]) if len(sys.argv) > 2 else 30.0

    control = deltas(
        parse(f"{out_dir}/control.before"), parse(f"{out_dir}/control.after")
    )
    commit = deltas(
        parse(f"{out_dir}/commit.before"), parse(f"{out_dir}/commit.after")
    )

    # net = commit block - control block, per series, then per action.
    rows = defaultdict(lambda: defaultdict(float))
    for key, value in commit.items():
        name, labels = label(key)
        rows[key][name] = value - control.get(key, 0.0)

    table = defaultdict(lambda: defaultdict(float))
    for key, per_name in rows.items():
        name, labels = label(key)
        net = list(per_name.values())[0]
        table[name][labels] = net

    print(f"per-action values (block of {int(n)} actions, control subtracted)")
    for name in sorted(table):
        print(f"\n{name}")
        for labels, value in sorted(table[name].items()):
            if abs(value) < 1e-9:
                continue
            print(f"   {value / n:12.4f}  {name}{labels}")


if __name__ == "__main__":
    main()

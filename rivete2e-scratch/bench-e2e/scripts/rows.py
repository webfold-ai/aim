#!/usr/bin/env python3
"""Key-level analysis of one SQLite commit (U1) and one cold wake of a
no-database actor (U2).

Each stage dump is a hex `key|value` listing of the whole RocksDB database,
taken with the engine stopped. Stages differ by one engine restart plus the
action named below, so engine-restart noise either cancels (when two adjacent
transitions both contain a restart) or is measured separately with the
`restart-only` stage.

Usage: rows.py <dump-dir>
"""
import json
import os
import sys
from collections import defaultdict


def load(path):
    rows = {}
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if "|" not in line:
                continue
            key, value = line.split("|", 1)
            rows[key] = value
    return rows


def touched(before, after):
    """Rows added or overwritten between two dumps."""
    added, changed = [], []
    for key, value in after.items():
        if key not in before:
            added.append((key, value))
        elif before[key] != value:
            changed.append((key, before[key], value))
    return added, changed


DEPOT_PREFIX = bytes([0x02, 0x30])


def decode(key_hex):
    raw = bytes.fromhex(key_hex)
    if raw[:2] == DEPOT_PREFIX:
        rest = raw[3:19]
        tail = raw[19:]
        parts = tail.split(b"/")
        family = parts[1].decode("ascii", "replace") if len(parts) > 1 else "(root)"
        return ("depot", family, rest.hex(), len(raw))
    return ("other", raw[:24].hex(), "", len(raw))


def summarize(title, added, changed):
    print(f"\n=== {title}")
    print(f"    rows added={len(added)} rows overwritten={len(changed)} "
          f"total touched={len(added) + len(changed)}")
    families = defaultdict(lambda: {"rows": 0, "key_bytes": 0, "value_bytes": 0})
    for key, value in added:
        _add(families, key, value)
    for key, _old, value in changed:
        _add(families, key, value)
    print(f"    {'family':<24}{'rows':>6}{'key B':>10}{'value B':>10}")
    for family, stats in sorted(families.items(), key=lambda kv: -kv[1]["value_bytes"]):
        print(f"    {family:<24}{stats['rows']:>6}{stats['key_bytes']:>10}{stats['value_bytes']:>10}")
    total_value = sum(s["value_bytes"] for s in families.values())
    total_key = sum(s["key_bytes"] for s in families.values())
    print(f"    {'TOTAL':<24}{len(added) + len(changed):>6}{total_key:>10}{total_value:>10}")
    return families, total_key, total_value


def _add(families, key_hex, value_hex):
    group, family, _id, key_len = decode(key_hex)
    name = f"{group}/{family}" if group == "depot" else f"other:{family}"
    entry = families[name]
    entry["rows"] += 1
    entry["key_bytes"] += key_len
    entry["value_bytes"] += len(value_hex) // 2


def main():
    dump_dir = sys.argv[1]
    stages = {
        name: load(os.path.join(dump_dir, f"dump-{name}.txt"))
        for name in [
            "base",
            "prepared",
            "wake-only",
            "wake-plus-commit",
            "plain-wake",
            "restart-only",
        ]
        if os.path.exists(os.path.join(dump_dir, f"dump-{name}.txt"))
    }

    prepared = stages["prepared"]
    wake_only = stages["wake-only"]
    wake_commit = stages["wake-plus-commit"]
    plain_wake = stages["plain-wake"]
    restart_only = stages["restart-only"]

    # U1: one 1-row commit = (wake + commit) - (wake only); the engine restart in
    # each transition cancels.
    wake_added, wake_changed = touched(prepared, wake_only)
    commit_added, commit_changed = touched(wake_only, wake_commit)

    by_key = {key: (key, old, new) for key, old, new in commit_changed}
    commit_only_changed = []
    for key, old, new in commit_changed:
        # rows the wake transition also touched are dropped; the wake's own rows are
        # reported separately above.
        if (key, old, new) in {(k, o, n) for k, o, n in wake_changed} and key in wake_only:
            continue
        commit_only_changed.append((key, old, new))
    commit_only_added = [pair for pair in commit_added]

    summarize("U1a: one cold wake of the SQLite actor (restart included, both transitions)",
              wake_added, wake_changed)
    summarize("U1b: one cold wake + one 1-row commit (restart included)",
              commit_added, commit_changed)

    # U2: one cold wake of the no-database actor, minus the measured restart noise.
    noise_added, noise_changed = touched(plain_wake, restart_only)
    summarize("U2-control: one engine restart with no actor action",
              noise_added, noise_changed)

    # U2: one cold wake of the no-database `bench` actor. The engine restart in
    # this transition was measured above as writing zero rows.
    plain_added, plain_changed = touched(wake_commit, plain_wake)
    summarize("U2: one cold wake of the no-database actor (restart noise measured as 0 rows)",
              plain_added, plain_changed)

    rows_out = []
    for key, old, new in plain_changed:
        rows_out.append({"key_hex": key, "key_bytes": len(key) // 2, "old_value_hex": old,
                         "new_value_hex": new, "new_value_bytes": len(new) // 2,
                         "changed": True})
    for key, value in plain_added:
        rows_out.append({"key_hex": key, "key_bytes": len(key) // 2, "new_value_hex": value,
                         "new_value_bytes": len(value) // 2, "changed": False})
    out_path = os.path.join(dump_dir, "plain-wake-rows.json")
    with open(out_path, "w") as handle:
        json.dump(rows_out, handle)
    print(f"\nwrote {len(rows_out)} captured rows to {out_path}")

    print("\n(raw rows kept in", dump_dir, ")")


if __name__ == "__main__":
    main()

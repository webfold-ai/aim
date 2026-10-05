#!/usr/bin/env python3
"""Key-level analysis for the rivete2e-b follow-up.

U1: rows written by one 1-row SQLite commit.
U2: rows written by one cold wake of the no-database `bench` actor.

Each stage is a full hex `key|value` listing of the RocksDB database taken with
the engine stopped (`bench-e2e/scripts/dump-db.sh`). Adjacent stages differ by one
engine restart plus the action named for the transition; the restart-only stage
measures the restart contribution so it can be subtracted rather than assumed.

Usage: rows2.py <u1u2-dir> <u2-dir>
"""
import json
import os
import re
import sys
from collections import defaultdict

PRINTABLE = re.compile(rb"[ -~]{4,}")
HEX = re.compile(r"^[0-9a-f]*$")


def value_bytes(text):
    """`udb ls` renders some values as text (Ids, UUIDs); the rest as hex."""
    return len(text) // 2 if HEX.match(text) else len(text.encode())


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
    added, changed = [], []
    for key, value in after.items():
        if key not in before:
            added.append((key, value))
        elif before[key] != value:
            changed.append((key, before[key], value))
    return added, changed


def classify(key_hex):
    """Coarse family for a raw UDB key."""
    raw = bytes.fromhex(key_hex)
    # Depot raw-path keys: 0x02 0x30 '/' <16-byte database id> '/FAMILY/...'
    if raw[:3] == b"\x02\x30/":
        parts = raw[19:].split(b"/")
        family = parts[1].decode("ascii", "replace") if len(parts) > 1 else "(root)"
        return f"depot/{family}"
    text = b" ".join(PRINTABLE.findall(raw)).decode("ascii", "replace")
    if not text:
        return f"opaque/{raw[:6].hex()}"
    return f"kv/{text[:80]}"


def tally(added, changed):
    families = defaultdict(lambda: {"rows": 0, "key_bytes": 0, "value_bytes": 0})
    for key, value in added:
        _add(families, key, value)
    for key, _old, value in changed:
        _add(families, key, value)
    return families


def _add(families, key_hex, value_hex):
    entry = families[classify(key_hex)]
    entry["rows"] += 1
    entry["key_bytes"] += len(key_hex) // 2
    entry["value_bytes"] += value_bytes(value_hex)


def report(title, added, changed, top=14):
    families = tally(added, changed)
    rows = len(added) + len(changed)
    key_bytes = sum(f["key_bytes"] for f in families.values())
    value_bytes = sum(f["value_bytes"] for f in families.values())
    print(f"\n=== {title}")
    print(f"    rows added={len(added)} overwritten={len(changed)} touched={rows} "
          f"key_bytes={key_bytes} value_bytes={value_bytes}")
    print(f"    {'family':<86}{'rows':>6}{'key B':>9}{'value B':>10}")
    for family, stats in sorted(families.items(), key=lambda kv: -kv[1]["value_bytes"])[:top]:
        print(f"    {family:<86}{stats['rows']:>6}{stats['key_bytes']:>9}{stats['value_bytes']:>10}")
    if len(families) > top:
        rest = sorted(families.items(), key=lambda kv: -kv[1]["value_bytes"])[top:]
        print(f"    ... {len(rest)} more families, "
              f"{sum(s['rows'] for _, s in rest)} rows, "
              f"{sum(s['value_bytes'] for _, s in rest)} value bytes")
    return families, rows, key_bytes, value_bytes


def net_rows(before_a, after_a, before_b, after_b):
    """Rows touched by transition A, minus rows touched by transition B."""
    a_added, a_changed = touched(before_a, after_a)
    b_added, b_changed = touched(before_b, after_b)
    b_values = {key: value for key, value in b_added}
    b_values.update({key: new for key, _old, new in b_changed})
    added = [pair for pair in a_added if pair[0] not in b_values]
    changed = [(key, old, new) for key, old, new in a_changed if b_values.get(key) != new]
    return added, changed


def main():
    u1_dir, u2_dir = sys.argv[1], sys.argv[2]

    prepared = load(f"{u1_dir}/dump-prepared.txt")
    wake_only = load(f"{u1_dir}/dump-wake-only.txt")
    wake_commit = load(f"{u1_dir}/dump-wake-plus-commit.txt")

    wake_added, wake_changed = touched(prepared, wake_only)
    both_added, both_changed = touched(wake_only, wake_commit)
    report("U1a: cold wake of the SQLite actor (engine restart included)", wake_added, wake_changed)
    report("U1b: cold wake + one 1-row commit (engine restart included)", both_added, both_changed)

    commit_added, commit_changed = net_rows(wake_only, wake_commit, prepared, wake_only)
    report("U1c: the 1-row commit alone (U1b minus U1a, restarts cancel)", commit_added, commit_changed)
    for key, value in commit_added:
        print(f"      + {classify(key):<40} key={len(key) // 2}B value={value_bytes(value)}B "
              f"{bytes.fromhex(key)[:60]!r}")
    for key, _old, value in commit_changed:
        print(f"      ~ {classify(key):<40} key={len(key) // 2}B value={value_bytes(value)}B "
              f"{bytes.fromhex(key)[:60]!r}")

    u2_prepared = load(f"{u2_dir}/dump-u2-prepared.txt")
    u2_wake = load(f"{u2_dir}/dump-u2-wake.txt")
    u2_restart = load(f"{u2_dir}/dump-u2-restart-only.txt")

    noise_added, noise_changed = touched(u2_wake, u2_restart)
    report("U2-control: one engine restart, no actor action", noise_added, noise_changed)

    wake2_added, wake2_changed = net_rows(u2_prepared, u2_wake, u2_wake, u2_restart)
    families, rows, key_bytes, value_bytes = report(
        "U2: one cold wake of the no-database actor (restart noise subtracted)",
        wake2_added, wake2_changed, top=20,
    )

    captured = []
    for key, value in wake2_added:
        captured.append({"family": classify(key), "key_hex": key, "key_bytes": len(key) // 2,
                         "value_text": value, "value_bytes": value_bytes(value), "changed": False})
    for key, old, value in wake2_changed:
        captured.append({"family": classify(key), "key_hex": key, "key_bytes": len(key) // 2,
                         "old_value_text": old, "value_text": value,
                         "value_bytes": value_bytes(value), "changed": True})
    out = f"{u2_dir}/wake-rows.json"
    with open(out, "w") as handle:
        json.dump(captured, handle)
    print(f"\nwrote {len(captured)} captured rows to {out}")
    print(f"wake totals: rows={rows} key_bytes={key_bytes} value_bytes={value_bytes}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""U1 + U2 analysis for the rivete2e-b follow-up (no rebuild required).

Inputs are the hex/tuple dumps written by dump-db.sh plus the Prometheus scrapes
from u1u2.sh. Produces:
  * U1: rows written by one 1-row SQLite commit, by key family
  * U2: rows written by one cold wake of the no-database `bench` actor
  * value-size accounting and alternative-encoding estimates for the U2 rows

Value sizes are exact where the engine CLI rendered a value as hex. Where it
decoded a value into a scalar the stored size is inferred from the type
(U64 -> 8 B, Id/Uuid -> 16 B, String -> its length). Key sizes are ESTIMATES:
`udb ls` prints decoded tuples for tuple-packed keys, so the packed byte length
is reconstructed from the tuple layout rather than observed.

Usage: analyse.py <u1u2-dir> <u2-dir>
"""
import json
import os
import re
import subprocess
import sys
from collections import defaultdict

HEX = re.compile(r"^([0-9a-f]{2})*$")
DEPOT_MAGIC = b"\x02\x30/"

# Rendered scalar sizes for values the CLI decoded instead of hexing.
SCALAR_BYTES = {"u64": 8, "i64": 8, "id": 16, "uuid": 16, "f64": 8}


def load(path):
    rows = {}
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if "|" in line:
                key, value = line.split("|", 1)
                rows[key] = value
    return rows


def value_bytes(text):
    if HEX.match(text):
        return len(text) // 2, "hex"
    stripped = text.strip()
    if stripped.isdigit():
        return 8, "u64"
    if re.fullmatch(r"[0-9a-z]{26}00", stripped) or re.fullmatch(r"[0-9a-f-]{36}", stripped):
        return 16, "id"
    return len(text.encode()), "text"


def touched(before, after):
    added, changed = [], []
    for key, value in after.items():
        if key not in before:
            added.append((key, value))
        elif before[key] != value:
            changed.append((key, before[key], value))
    return added, changed


def net(before_a, after_a, before_b, after_b):
    """Rows touched in transition A, minus rows touched in transition B."""
    a_added, a_changed = touched(before_a, after_a)
    b_added, b_changed = touched(before_b, after_b)
    b_values = dict(b_added)
    b_values.update({key: new for key, _old, new in b_changed})
    added = [pair for pair in a_added if pair[0] not in b_values]
    changed = [(key, old, new) for key, old, new in a_changed if b_values.get(key) != new]
    return added, changed


def classify_key(key):
    return depot_family(key) if HEX.match(key) else tuple_family(key)


def depot_family(key):
    raw = bytes.fromhex(key)
    if raw[:3] == DEPOT_MAGIC:
        parts = raw[19:].split(b"/")
        return "depot/" + (parts[1].decode() if len(parts) > 1 else "(root)")
    return None


def tuple_family(key):
    """Gasoline/pegboard keys render as `rivet (0)/gasoline (1)/...`."""
    segments = key.split("/")
    parts = []
    for segment in segments:
        name = segment.split(" (")[0].strip()
        parts.append(name)
    keep = [p for p in parts if p and not re.fullmatch(r"[0-9a-z]{26}00", p)]
    return "/".join(keep[:4]) if keep else "(empty)"


def estimate_key_bytes(key, family):
    """FDB tuple layout: String = 1+2+len, U64 = 1+8, nested = 1+inner, plus the
    19-byte database prefix and its separator."""
    total = 20  # prefix + '/'
    if family is not None and family.startswith("depot/"):
        return len(bytes.fromhex(key))
    for segment in key.split("/"):
        total += 1 + 2 + len(segment.split(" (")[0])
        if " (" in segment:
            total += 1 + 8  # the numeric sub-key
    return total


def report(title, rows, top=12):
    families = defaultdict(lambda: {"rows": 0, "key": 0, "value": 0, "forms": defaultdict(int)})
    for key, value in rows:
        family = depot_family(key) if HEX.match(key) else tuple_family(key)
        size, form = value_bytes(value)
        entry = families[family]
        entry["rows"] += 1
        entry["key"] += estimate_key_bytes(key, family)
        entry["value"] += size
        entry["forms"][form] += 1
    print(f"\n=== {title}")
    print(f"    {'family':<58}{'rows':>6}{'key B*':>10}{'value B':>10}  value forms")
    for family, stats in sorted(families.items(), key=lambda kv: -kv[1]["value"])[:top]:
        forms = ",".join(f"{k}:{v}" for k, v in sorted(stats["forms"].items()))
        print(f"    {family[:58]:<58}{stats['rows']:>6}{stats['key']:>10}{stats['value']:>10}  {forms}")
    if len(families) > top:
        rest = sorted(families.items(), key=lambda kv: -kv[1]["value"])[top:]
        print(f"    ... {len(rest)} more families, {sum(s['rows'] for _, s in rest)} rows, "
              f"{sum(s['value'] for _, s in rest)} value bytes")
    rows_total = sum(s["rows"] for s in families.values())
    key_total = sum(s["key"] for s in families.values())
    value_total = sum(s["value"] for s in families.values())
    print(f"    {'TOTAL':<58}{rows_total:>6}{key_total:>10}{value_total:>10}")
    return families, rows_total, key_total, value_total


def compress(data, algorithm):
    if algorithm == "zstd":
        proc = subprocess.run(["zstd", "-19", "-c"], input=data, capture_output=True)
        return len(proc.stdout)
    if algorithm == "lz4":
        try:
            import lz4.frame
        except ImportError:
            return None
        return len(lz4.frame.compress(data))
    raise ValueError(algorithm)


def main():
    u1_dir, u2_dir = sys.argv[1], sys.argv[2]

    print("#" * 78)
    print("# U1: one 1-row SQLite commit")
    print("#" * 78)
    prepared = load(f"{u1_dir}/dump-prepared.txt")
    wake_only = load(f"{u1_dir}/dump-wake-only.txt")
    wake_commit = load(f"{u1_dir}/dump-wake-plus-commit.txt")

    wake_rows = [(key, value) for key, value in touched(prepared, wake_only)[0]]
    wake_rows += [(key, new) for key, _old, new in touched(prepared, wake_only)[1]]
    both = [(key, value) for key, value in touched(wake_only, wake_commit)[0]]
    both += [(key, new) for key, _old, new in touched(wake_only, wake_commit)[1]]
    commit_rows = [(key, value) for key, value in net(wake_only, wake_commit, prepared, wake_only)[0]]
    commit_rows += [(key, new) for key, _old, new in net(wake_only, wake_commit, prepared, wake_only)[1]]

    report("U1a: cold wake of the SQLite actor (engine restart included)", wake_rows)
    report("U1b: cold wake + one 1-row commit (engine restart included)", both)
    families, rows, key_bytes, commit_value_bytes = report(
        "U1c: the 1-row commit alone (U1b minus U1a, key-level)", commit_rows
    )
    # Depot keys are keyed by txid and are deterministic per commit, so the commit's
    # rows are the depot delta between the two transitions; Gasoline rows are keyed by
    # workflow iteration and do not subtract cleanly across restarts (see RESULT.md).
    def depot_only(rows):
        return [(key, value) for key, value in rows
                if HEX.match(key) and depot_family(key)]

    wake_depot = depot_only(wake_rows)
    both_depot = depot_only(both)
    commit_depot = depot_only(commit_rows)
    report("U1a-depot: Depot rows written by the cold wake", wake_depot)
    report("U1b-depot: Depot rows written by the wake plus the 1-row commit", both_depot)
    wake_families = {family: stats for family, stats in
                     [(f, s) for f, s in
                      [(classify_key(k), None) for k, _ in wake_depot]]} if False else None
    print("\n    every Depot row of the commit, in order:")
    for key, value in commit_depot:
        family = depot_family(key) if HEX.match(key) else tuple_family(key)
        size, form = value_bytes(value)
        print(f"      {family:<22} key={estimate_key_bytes(key, family):>4} B "
              f"value={size:>6} B ({form})  {bytes.fromhex(key)[:70]!r}")

    print()
    print("#" * 78)
    print("# U2: one cold wake of the no-database actor")
    print("#" * 78)
    u2_prepared = load(f"{u2_dir}/dump-u2-prepared.txt")
    u2_wake = load(f"{u2_dir}/dump-u2-wake.txt")
    u2_restart = load(f"{u2_dir}/dump-u2-restart-only.txt")

    noise_added, noise_changed = touched(u2_wake, u2_restart)
    noise_rows = [(key, value) for key, value in noise_added]
    noise_rows += [(key, new) for key, _old, new in noise_changed]
    report("U2-control: one engine restart, no actor action", noise_rows)

    wake_added, wake_changed = net(u2_prepared, u2_wake, u2_wake, u2_restart)
    wake_rows = [(key, value) for key, value in wake_added]
    wake_rows += [(key, new) for key, _old, new in wake_changed]
    families, rows, key_bytes, wake_value_bytes = report(
        "U2: one cold wake, restart noise subtracted (key-level)", wake_rows, top=14
    )

    # ---- alternative encodings on the captured values only
    raw_values = []
    for key, value in wake_rows:
        if HEX.match(value):
            raw_values.append(bytes.fromhex(value))
        else:
            raw_values.append(value.encode())
    captured = sum(len(v) for v in raw_values)
    print(f"\n    captured values: {len(raw_values)} values, {captured} bytes total")

    per_value_zstd = [compress(v, "zstd") for v in raw_values if v]
    per_value_lz4 = [compress(v, "lz4") for v in raw_values if v]
    zstd_total = sum(per_value_zstd) + len(raw_values) - len(per_value_zstd)
    lz4_total = (sum(x for x in per_value_lz4 if x is not None)
                 + len(raw_values) - len([x for x in per_value_lz4 if x is not None]))
    joined = b"".join(raw_values)
    batch_zstd = compress(joined, "zstd")
    batch_lz4 = compress(joined, "lz4")
    print(f"    (a) as stored (text/hex rendering):            {captured} B  100.0%")
    print(f"    (c) zstd -19 per value:                        {zstd_total} B  "
          f"{100.0 * zstd_total / captured:.1f}%")
    print(f"    (c) lz4 frame per value:                       {lz4_total} B  "
          f"{100.0 * lz4_total / captured:.1f}%")
    print(f"    (d) zstd -19 over the concatenated wake:       {batch_zstd} B  "
          f"{100.0 * batch_zstd / captured:.1f}%")
    print(f"    (d) lz4 frame over the concatenated wake:      {batch_lz4} B  "
          f"{100.0 * batch_lz4 / captured:.1f}%")
    print("    (b) CBOR / MessagePack: python `cbor2` and `msgpack` are not installed on")
    print("        this host and there is no offline wheel, so those two rows are skipped")

    # ---- key-side accounting
    prefixes = defaultdict(int)
    for key, _value in wake_rows:
        family = depot_family(key) if HEX.match(key) else tuple_family(key)
        prefixes[family] += estimate_key_bytes(key, family)
    print(f"\n    key bytes (estimated packed length): {key_bytes} B vs value bytes "
          f"{value_bytes} B")
    print("    longest shared prefix per family (upper bound on prefix compression):")
    by_family = defaultdict(list)
    for key, _value in wake_rows:
        family = depot_family(key) if HEX.match(key) else tuple_family(key)
        by_family[family].append(key)
    for family, keys in sorted(by_family.items(), key=lambda kv: -len(kv[1]))[:5]:
        if len(keys) < 2:
            continue
        shortest = min(keys, key=len)
        prefix = 0
        for chars in zip(*keys):
            if len(set(chars)) != 1:
                break
            prefix += 1
        print(f"      {family[:52]:<52} {len(keys):>4} rows  shared prefix "
              f"{prefix} chars of a {len(shortest)}-char key")

    out = {
        "commit_rows": [
            {
                "family": depot_family(key) if HEX.match(key) else tuple_family(key),
                "key_hex": key,
                "key_bytes": estimate_key_bytes(
                    key, depot_family(key) if HEX.match(key) else tuple_family(key)
                ),
                "value_text": value,
                "value_bytes": value_bytes(value)[0],
            }
            for key, value in commit_rows
        ],
        "wake_rows": [
            {
                "family": depot_family(key) if HEX.match(key) else tuple_family(key),
                "key": key,
                "key_bytes": estimate_key_bytes(
                    key, depot_family(key) if HEX.match(key) else tuple_family(key)
                ),
                "value_text": value,
                "value_bytes": value_bytes(value)[0],
                "value_hex": value if HEX.match(value) else None,
            }
            for key, value in wake_rows
        ],
    }
    path = f"{u2_dir}/captured-rows.json"
    with open(path, "w") as handle:
        json.dump(out, handle)
    print(f"\nwrote captured rows to {path}")


if __name__ == "__main__":
    main()

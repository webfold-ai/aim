#!/usr/bin/env python3
"""Secret inventory for a Ghost blog host.

Prints ONLY: the config key path, whether a value is present, and a length class.
Never prints, logs, or writes a secret value. Safe to paste output anywhere.
"""
import json
import sys

CLASSES = [
    (0, 0, "empty"),
    (1, 15, "1-15"),
    (16, 23, "16-23"),
    (24, 31, "24-31"),
    (32, 47, "32-47"),
    (48, 10**9, "48+"),
]


def classify(v):
    if not isinstance(v, str):
        return "non-string"
    n = len(v)
    for lo, hi, name in CLASSES:
        if lo <= n <= hi:
            return name
    return "?"


def walk(obj, prefix=""):
    out = []
    if isinstance(obj, dict):
        for k, v in obj.items():
            path = f"{prefix}{k}"
            if isinstance(v, (dict, list)):
                out += walk(v, path + ".")
            else:
                out.append((path, v))
    elif isinstance(obj, list):
        for i, v in enumerate(obj):
            out += walk(v, f"{prefix}[{i}].")
    return out


def is_secretish(key):
    k = key.lower()
    return any(w in k for w in ("pass", "secret", "token", "key", "credential", "auth"))


cfg = json.load(open(sys.argv[1]))
rows = walk(cfg)
secrets = [(k, v) for k, v in rows if is_secretish(k)]
present = [(k, v) for k, v in secrets if isinstance(v, str) and v.strip()]
nulls = [(k, v) for k, v in secrets if v in (None, "", "NULL")]

print(f"config: {sys.argv[1]}")
print(f"  total leaf values      : {len(rows)}")
print(f"  secret-shaped keys     : {len(secrets)}")
print(f"    with a live value    : {len(present)}")
print(f"    empty/NULL (unused)  : {len(nulls)}")
print("  inventory (name / length class only):")
for k, v in sorted(present):
    print(f"    {k:<45} len={classify(v)}")
for k, _ in sorted(nulls):
    print(f"    {k:<45} (empty)")

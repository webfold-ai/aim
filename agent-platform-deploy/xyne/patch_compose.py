#!/usr/bin/env python3
"""Inject `privileged: true` into every service of the repo's docker-compose.local.yml.

The xyne-spaces repo ships its own compose file for its infrastructure (postgres with
wal_level=logical, redis, zero-cache, ...). Those services are declared without
`privileged: true`, and in a nested-LXC environment runc cannot apply capabilities,
so every one of them dies with:

    unable to apply caps: operation not permitted

This walks only the `services:` block and adds the key to each service that does not
already have it. It is deliberately a text transform: the repo's compose file uses
YAML anchors and merge keys that a naive yaml.safe_load would rewrite or drop.
"""
import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else "docker-compose.local.yml"

with open(path) as fh:
    lines = fh.readlines()

out = []
in_services = False
service = None          # service name currently being patched
service_indent = None
patched = []

for line in lines:
    # top-level key (no indentation) -> track whether we are inside `services:`
    if line and not line[0].isspace():
        in_services = line.startswith("services:")
        service = None
        out.append(line)
        continue

    if not in_services:
        out.append(line)
        continue

    stripped = line.strip()

    # a service header sits at exactly two spaces of indentation
    m = re.match(r"^ {2}([A-Za-z0-9_.-]+):\s*$", line)
    if m:
        service = m.group(1)
        service_indent = 2
        out.append(line)
        continue

    # first key of a service body
    if service is not None:
        m2 = re.match(r"^ {4}([A-Za-z0-9_.-]+):", line)
        if m2 and m2.group(1) != "privileged":
            out.append(" " * service_indent + "  privileged: true\n")
            patched.append(service)
            service = None
        elif m2 and m2.group(1) == "privileged":
            service = None

    out.append(line)

with open(path, "w") as fh:
    fh.writelines(out)

print(f"privileged injected into: {', '.join(patched) if patched else '(none)'}")
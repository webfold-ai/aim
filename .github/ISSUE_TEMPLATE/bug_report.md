---
name: Bug report
about: A detection bug, server bug, or anything else that's broken
title: ''
labels: bug
assignees: ''
---

**Do not include real PII in this issue.** Use the `pii-svc --stdin` mode to
scrub a repro first if you need to. Security-sensitive bugs go to
`SECURITY.md`, not here.

## What happened

<!-- Input text (PII-scrubbed), the curl/request you sent, what you expected, what you got -->

## Reproducer

```bash
# minimal repro — please make this self-contained
```

## Environment

- `pii-svc` version / commit:
- Build: `docker compose up` / `cargo run` / GHCR image (which tag?)
- `PII_*` env vars set (names only, not values):
- OS / arch:

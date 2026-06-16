# Upstream Import — historical

> **This procedure no longer applies.** The `upstream/zeroid/` git
> subtree was removed on 2026-06-16 once the Rust port reached feature
> parity (Phases 1–5 of `ROADMAP.md`). This file is kept as a record
> for anyone reading the git log around that change.

## What used to live here

A git-subtree-driven workflow for keeping a vendored, read-only copy
of [`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid) (Go)
at `upstream/zeroid/` while we ported its design surfaces into the
`crates/aim-*` Rust crates.

Original procedure:

```bash
git subtree add  --prefix=upstream/zeroid upstream main --squash   # one-off import
git subtree pull --prefix=upstream/zeroid upstream main --squash   # later upstream syncs
```

## Why it was removed

- All design surfaces the upstream provided are now implemented in
  `crates/aim-core` / `aim-issuer` / `aim-broker` / `aim-server` and
  covered by tests.
- AIM-original surfaces (RFC 8693 broker, SpiceDB `may_act`, the
  operator console, the Rust SDK) have no upstream counterpart, so
  there is no ongoing benefit from keeping a diff base for upstream
  syncs.
- The subtree was `.dockerignore`'d and `workspace.exclude`'d, so it
  contributed nothing to the build — only to repo size and to a
  procedural surface (this file) that nobody was ever going to use.

## If you ever need the upstream code again

- The URL is stable: <https://github.com/highflame-ai/zeroid>.
- The last-vendored snapshot is the parent of the removal commit in
  this repository (search the git log for the message removing
  `upstream/zeroid/`). That tree was upstream `8843988`.
- Don't re-subtree it. If you need to reference a specific Go file,
  link to it on the upstream's GitHub at the SHA you care about.

Attribution per Apache-2.0 §4 is preserved in `NOTICE.md`.

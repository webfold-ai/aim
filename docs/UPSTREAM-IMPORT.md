# Upstream Import Procedure

How to bring `highflame-ai/zeroid` history into AIM as a `git subtree`
under `upstream/zeroid/`. Run once, on a clean clone, by an operator
with push access to `sanguinehost/aim`.

---

## Why subtree (not submodule)

- **No external dependency at clone time.** A fresh `git clone
  sanguinehost/aim` works without internet access to the upstream.
- **History preserved selectively.** `--squash` keeps the upstream
  history visible via the squash commit's body without bloating
  AIM's git history.
- **Selective lift.** AIM-original Rust code lives in `crates/aim-*`.
  Upstream-derived design lives under `upstream/zeroid/` and is
  ported *deliberately* into Rust crates with clear `// Origin:`
  comments rather than imported wholesale.

A submodule would force every clone to fetch from the upstream and
couples our CI to the upstream's availability. A subtree is one-time.

## Language note

**Upstream is Go; AIM is Rust.** This is a semantic hard fork, not a
language-preserving lift. We do not cross-compile, do not shell out
to upstream binaries, and do not use any Go tooling in AIM's build.
The `upstream/zeroid/` directory is reference material — read it,
diff against future upstream pulls, but do not try to compile it.

The Cargo workspace excludes `upstream/zeroid/` explicitly. `cargo
build` ignores it; `cargo test` ignores it; `cargo clippy` ignores
it. If you ever see Cargo trying to read those files, the workspace
exclusion has regressed and that is a bug.

## Status (post-import)

The subtree was added on 2026-05-09 (pre-update completion was
2026-05-10) at upstream commit `8843988`. Verify the current state
by running:

```bash
git -C /home/ctown/projects/sanguinehost/aim log --oneline | grep -i zeroid
# Expected output:
#   <sha> Merge commit '<inner-sha>' as 'upstream/zeroid'
#   <sha> Squashed 'upstream/zeroid/' content from commit 8843988
```

---

## Prerequisites

- AIM repo cloned, on `main`, working tree clean.
- Upstream URL: `https://github.com/highflame-ai/zeroid`
- Upstream branch: `main` (verify before running; if upstream uses a
  different default branch, adjust)

---

## Procedure

```bash
# 0. Verify clean state
cd /home/ctown/projects/sanguinehost/aim
git status                          # working tree clean
git log -1 --oneline                # confirm latest commit is the seed
git remote -v                       # only `origin = sanguinehost/aim`

# 1. Add the upstream remote (allows future fetches for selective backport)
git remote add upstream https://github.com/highflame-ai/zeroid.git
git fetch upstream main             # confirm reachable

# 2. Subtree-add under upstream/zeroid/, squashed
git subtree add --prefix=upstream/zeroid upstream main --squash

# This produces TWO commits:
#   1. "Squashed 'upstream/zeroid/' content from commit <sha>"
#   2. "Merge commit '<sha>' as 'upstream/zeroid'"
# Inspect with:
git log --oneline -5

# 3. Push
git push origin main
```

---

## After import

Once the subtree is in, do NOT modify files under `upstream/zeroid/`
directly. The convention is:

- **Reading**: read freely; treat it as the canonical reference.
- **Lifting**: when AIM needs upstream functionality, copy the
  relevant file into `crates/aim-*/src/` with a header comment:
  ```rust
  // Origin: upstream/zeroid/src/<path> @ <upstream sha>
  // Adapted: <one-line summary of changes>
  ```
- **Backporting**: if AIM-original code in `crates/aim-*` is suitable
  for upstream contribution, prepare a patch against `upstream/zeroid`
  in a fresh worktree and submit upstream via the standard PR process.
  Do not push our local subtree commits to upstream.

---

## Future upstream syncs

When `highflame-ai/zeroid` releases a new version we want to absorb:

```bash
git fetch upstream main
git subtree pull --prefix=upstream/zeroid upstream main --squash
# Resolve any conflicts in upstream/zeroid/ (rare since we don't
# modify it). Inspect what changed; lift any new improvements into
# crates/aim-* deliberately.
git push origin main
```

A sync is **not** automatic. We only sync when there's a specific
upstream improvement we want.

---

## What to NOT lift

The following upstream surfaces are explicitly out of scope for AIM:

- Account management / login UI. AIM accepts upstream tokens; it
  doesn't authenticate humans.
- Webhooks / outbound integrations. AIM is sync-only; if revocation
  needs push semantics, that's iter-20 (deferred).
- SAML / WS-Federation. We only do OIDC + RFC 8693.

If the upstream lacks a feature AIM needs (e.g., the broader RFC 8693
broker, SpiceDB `may_act`, Idempotency-Key support), implement it in
`crates/aim-*` as AIM-original code. Mark with `// AIM-original`
header per the NOTICE.md convention.

---

## License sanity check

Before merging the subtree commit, verify upstream's `LICENSE` file
shows Apache-2.0:

```bash
head -5 upstream/zeroid/LICENSE
# Expect: "Apache License" / "Version 2.0, January 2004"
```

If upstream has changed license, abort the import and escalate. AIM
is Apache-2.0; license fragmentation is not acceptable inside the
workspace.

---

## Smoke test post-import

```bash
cargo check --workspace             # AIM crates still compile (subtree
                                    # is excluded from workspace; verify
                                    # workspace.exclude in Cargo.toml)
cargo build -p aim-core             # at least one crate builds clean
ls upstream/zeroid/                 # confirm files are present
git log --diff-filter=A --name-only -1 | head -20
                                    # newly-added files; spot-check
```

If any step fails, do not push. Investigate before proceeding.

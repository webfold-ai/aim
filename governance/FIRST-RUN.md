# First run: `ptyktos-governance-check` against three real repos

Date: 2026-09-29. Machine: this session's sandbox. Tool: `governance/bin/ptyktos-governance-check`
at the revision committed alongside this file. `lake` (Lean 4) is installed on `PATH`
(`/usr/bin/lake`). Nothing below is invented — every PASS/FAIL/WARN/N/A line is the literal
output of a real run, reproduced verbatim except for truncation noted inline.

None of these three repos currently pass. That is the expected, valid result: PR #3 (the
source of this standard) is still open against `webfold` itself, and neither
`superdocuments` nor `webfold-bench` has adopted any part of the standard yet. This run
exists to prove the checker discriminates real gaps, not to produce a green checkmark.

---

## 1. `/home/ctown/projects/webfold` (branch `main`, PR #3 not merged)

Command: `ptyktos-governance-check --repo /home/ctown/projects/webfold --arc-commits 15`
Exit code: **1**

```
[a] agents_dod                   FAIL   — AGENTS.md not found at repo root
[b] formal_verification          FAIL   — lake build timed out after 300s
[c] check_sh_gate                FAIL   — no tools/<name>/check.sh found
[d] negative_mutation_controls   FAIL   — no tools/<name>/controls.sh found
[e] perimeter_audit              FAIL   — 7 files over 1500 lines, src/ fanout 50 (ceiling 12)
[f] claims_discipline            WARN   — 12 unverified performance-claim lines (docs/INVESTOR_TECHNICAL_PRIMER.md, docs/PERFORMANCE.md)
[g] arc_block                    WARN   — 15/15 scanned commits missing SCOPE:/REGISTER:/GATE:
--- blocking checks: 0/5 ---
RESULT: FAIL (5 check(s) failing)
```

**Reading this honestly:**

- (a), (c), (d) FAIL exactly as expected — `AGENTS.md`, `tools/webfold/check.sh`, and
  `tools/webfold/controls.sh` are additions in PR #3's diff; `main` predates all three.
  Confirmed directly: `git show origin/feat/dod-acceptance-criteria-governance:AGENTS.md`
  resolves; `git -C webfold show main:AGENTS.md` does not.
- (b) is the interesting one. **`proof/lakefile.lean`, `WebfoldMath.lean`, and
  `WebfoldProofs.lean` already exist on `main`** — the Lean proof scaffold predates PR #3
  (documented as Known Defect 2 in `STANDARD.md` §7). A static grep of every `.lean` file
  under `proof/` found **zero `sorry` and zero `axiom` occurrences** — the source text
  itself is structurally clean. What failed is the *build gate*: `lake build` did not
  finish within the 300s budget this run allowed it (`proof/lakefile.lean` requires a local
  `aeneas` checkout at `../../aeneas/backends/lean`, which is present and pre-built on this
  machine, so the delay is genuine Lean elaboration time for this proof, not a missing
  dependency). **This is a real PARTIAL, not a clean PASS and not a clean FAIL-on-content**:
  the checker correctly refuses to call an unfinished build "0 axioms / 0 sorries verified,"
  because a build that hasn't finished hasn't verified anything — grep-only evidence is
  `anchor`-grade at best, not `tested`. A rerun with `--lake-timeout 1800` or longer is the
  honest way to get a real verdict here; this report does not round a timeout up to a pass.
- (e): `src/bin/webfold_mcp.rs` (2783 lines), `src/engine.rs` (2697), `src/mcp.rs` (2610),
  `src/wasm.rs` (2131), `src/lift.rs` (1922), `src/layout.rs` (1764), `src/main.rs` (1525)
  all exceed 1,500 lines, and `src/` itself has 50 immediate `.rs` files against a fanout
  ceiling of 12. Every one of these files is *already* listed in the PR #3 draft
  `exempt.txt` (see ground truth pulled in `STANDARD.md`) with matching or higher ceilings —
  the checker doesn't see that exemption here because `exempt.txt` does not exist on `main`
  yet either. Once PR #3 lands, this check should re-run and pass via the exemptions it
  introduces; until then, `main` genuinely violates its own future perimeter budget.
- (f): 12 unverified-claim lines, concentrated in `docs/INVESTOR_TECHNICAL_PRIMER.md` and
  `docs/PERFORMANCE.md` — e.g. "0.15ms per page, 100% token signal-to-noise",
  "Over 85% of high-volume ingestion...", a full BLAKE3 percentage-breakdown table. Some of
  these (the `PERFORMANCE.md` table) sit inside a document whose whole purpose is reporting
  measurements, so the *document* is evidence-grade even where an individual table row
  doesn't restate "measured" — this is a known precision/recall tradeoff in the checker's
  line-window heuristic, not a claim that these numbers are fabricated. Listed here for a
  human to adjudicate per Rule of Evidence (`STANDARD.md` §2), not silently dropped.
- (g): all 15 scanned commits touching `src/` or `Cargo.toml` predate the Arc Block
  convention (`AGENTS.md` doesn't exist on `main`) — 15/15 missing is the correct, expected
  reading of "this repo hasn't adopted Arc Blocks yet," not a defect in 15 individual
  commits.

## 2. `/home/ctown/projects/superdocuments` (branch `main`)

Command: `ptyktos-governance-check --repo /home/ctown/projects/superdocuments --arc-commits 15`
Exit code: **1**

```
[a] agents_dod                   FAIL   — AGENTS.md not found at repo root
[b] formal_verification          FAIL   — proof/ directory not found
[c] check_sh_gate                FAIL   — no tools/<name>/check.sh found
[d] negative_mutation_controls   FAIL   — no tools/<name>/controls.sh found
[e] perimeter_audit              FAIL   — 5 files over 1500 lines (up to 2341)
[f] claims_discipline            WARN   — 1 unverified claim (docs/REPORT.md:99, a GLiNER2.5-Decide accuracy row)
[g] arc_block                    WARN   — 15/15 scanned commits missing SCOPE:/REGISTER:/GATE:
--- blocking checks: 0/5 ---
RESULT: FAIL (5 check(s) failing)
```

`superdocuments` has never adopted any part of this standard — no `AGENTS.md`, no `proof/`,
no `tools/`, no `exempt.txt`. This is not a partial-credit repo; it is a clean, total FAIL
on every blocking pillar, and that is the correct classification, not a checker bug.
`src/document.rs` (2341 lines), `src/html/entities.rs` (2137), `src/pdf/parser/parse.rs`
(2045), `src/pdf/mod.rs` (2023), and `src/markdown.rs` (1579) all exceed the 1,500-line
ceiling with no `exempt.txt` to register the debt.

## 3. `/home/ctown/projects/webfold-bench` (branch `stealth-model`, this repo's own bench)

Command: `ptyktos-governance-check --repo /home/ctown/projects/webfold-bench --arc-commits 15`
Exit code: **1**

```
[a] agents_dod                   FAIL   — AGENTS.md not found at repo root
[b] formal_verification          FAIL   — proof/ directory not found
[c] check_sh_gate                FAIL   — no tools/<name>/check.sh found
[d] negative_mutation_controls   FAIL   — no tools/<name>/controls.sh found
[e] perimeter_audit              N/A    — no 'src/' directory to audit
[f] claims_discipline            WARN   — 7 unverified performance-claim lines across docs/
[g] arc_block                    N/A    — no commits in the last 15 touching src/ or Cargo.toml
--- blocking checks: 1/5 ---
RESULT: FAIL (4 check(s) failing)
```

`webfold-bench` is not a Rust crate — it is measurement/chaos-engineering infrastructure
(`bench/`, `docs/`, `research/`, Docker Compose) with no `src/` tree and no direct commits
to `src/`/`Cargo.toml`. Checks (e) and (g) correctly report **N/A**, not PASS: there is
nothing under `src/` to have violated a limit, and there is no commit history the Arc Block
convention could apply to. An earlier draft of this run forced `--src-dir bench --src-ext
.rs` to give check (e) "something to look at" — that produced a hollow PASS (zero `.rs`
files matched, so nothing could have failed). That PASS was discarded before this report
was written: a check that cannot fail has zero evidentiary weight, per this standard's own
Rule of Evidence (`STANDARD.md` §2), so a vacuous pass is strictly worse than an honest N/A
and is not reported as a result here.

`README.md`'s "Measured baseline" table (peak RSS / wall time / CPU time per path) does
*not* trip check (f) — those rows sit directly under a "Real numbers, this machine..."
disclaimer and a dated measurement log link (`bench/measured-2026-09-20.md`), which the
evidence-window heuristic picks up. The 7 flagged lines are all in `docs/*.md` — capacity
planning, SRE runbook, and chaos-doc prose making claims like "2.6x-slower cold case" and
"30-40% headroom" without an adjacent measurement pointer in that specific document.

---

## Summary

| Repo | a | b | c | d | e | f | g | Exit |
|---|---|---|---|---|---|---|---|---|
| webfold (main) | FAIL | FAIL (timeout, not content) | FAIL | FAIL | FAIL | WARN (12) | WARN (15/15) | 1 |
| superdocuments | FAIL | FAIL | FAIL | FAIL | FAIL | WARN (1) | WARN (15/15) | 1 |
| webfold-bench | FAIL | FAIL | FAIL | FAIL | N/A | WARN (7) | N/A | 1 |

Zero of three repos pass today. `webfold` is the closest — its Lean proof source is already
clean by grep, and PR #3 (once merged) supplies (a), (c), (d), and the `exempt.txt` that
would fix most of (e)'s current violations in one commit. `superdocuments` and
`webfold-bench` have not started adopting the standard at all. No result in this file was
adjusted, rounded, or suppressed to make a number look better than the tool actually
produced.

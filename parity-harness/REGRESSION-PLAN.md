# REGRESSION-PLAN.md — Full Parity Testing & Regression Harness Plan

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

This plan extends patterns that already work in `webfold-bench` (SHA-256
fixture manifests, per-track `.provenance.json`, cold/hot median sampling) to
close the gaps documented in [HARNESS-MAP.md](./HARNESS-MAP.md) and
[PARITY-MATRIX.md](./PARITY-MATRIX.md). It does not propose new tooling
where the existing tooling already works — the problem is coverage and
consistency, not missing infrastructure.

## 1. What already works — keep it

- **SHA-256 fixture manifests** (`document-fixture-sha256-2026-09-24.txt`,
  `html-fixture-sha256-2026-09-24.txt`): flat, greppable, per-fixture. This
  is the fixture-pinning pattern; extend it to every new fixture set rather
  than inventing a database.
- **Per-track `.provenance.json`**: the best examples
  (`document-rust-cold-hot-2026-09-24.provenance.json`,
  `document-vs-incumbents-2026-09-25.provenance.json`) record git commits for
  *every* repo involved (webfold, bench, hashtrinity, apeiron), rustc
  version, CPU model, exact command, and SHA-256 of fixtures/binary/manifest.
  This is the provenance bar every track should hit — two tracks currently
  don't (§3).
- **Cold/hot median-of-N sampling** (2 warmups, 7 hot samples, 7 cold
  samples, per Track A/B/D): keep this cadence as the default; OpenSERP's
  3-repeat sampling (§3) is the outlier to fix, not the norm to copy.
- **Honest negative disclosure**: Track B's absent quality column, Track D's
  cold-path regression on tiny files, the tas-media-proxy cold-slower
  finding, the robustness harness's red recovery/spike runs — none of these
  were hidden or excised. Keep this discipline; it's the single strongest
  asset in the existing program and the thing most worth protecting as the
  suite grows.

## 2. Fixture registry

**Structure** (extends the existing per-track manifest pattern into one
registry):

```
webfold-bench/fixtures/registry.json
webfold-bench/fixtures/<domain>/<fixture>.{html,pdf,docx,...}
webfold-bench/fixtures/<domain>/<fixture>.sha256
webfold-bench/fixtures/<domain>/<fixture>.provenance.json   # source, license, date collected
```

`registry.json` is the index: fixture path → SHA-256 → domain (html/document/
serp/dynamic-workflow/ocr) → which tracks consume it → last-verified date.
This is additive over what exists — `document-fixture-sha256-2026-09-24.txt`
and `html-fixture-sha256-2026-09-24.txt` become domain-scoped shards of this
registry rather than being replaced.

**Rule:** no fixture enters the registry without a `.provenance.json`
recording where it came from (synthetic/hand-authored, scraped-and-licensed,
or vendored from an incumbent's own test suite — as `firecrawl_compat.rs`'s
6 fairness-ported cases and Track A/B's corpora already are, informally).
`firecrawl_compat.rs` is the negative example to fix: it cites a local path
on a third party's machine with no commit pin (HARNESS-MAP §3) — every
vendored-from-upstream fixture must record the upstream commit SHA it was
copied from, not a filesystem path.

## 3. Provenance discipline — close the two gaps

Two tracks currently lack `.provenance.json`
(`serp-vs-openserp-2026-09-25.json`, `ocr-vs-incumbents-2026-09-27.json`,
per HARNESS-MAP §0.3). Fix: generate the missing provenance files using the
same schema as `document-vs-incumbents-2026-09-25.provenance.json` (the
best-documented example — it has `tool_resolutions` with exact binary paths
and versions). This is mechanical, not a design problem — the schema to copy
already exists in this repo.

Every `.provenance.json` going forward must include, at minimum, the fields
already present in the *best* existing examples:
- Git commit for every repo involved in producing the binary under test
  (not just the one being benchmarked — Track A/B's provenance already does
  this correctly, recording webfold + bench + hashtrinity + apeiron commits).
- `dirty_entries` count per repo, honestly, the way Track A's provenance
  already does (6 + 8 uncommitted files disclosed, not hidden). A dirty
  build is not disqualifying if disclosed; an undisclosed one is.
- rustc/tool version, CPU model, exact invoked command.
- Incumbent tool version/commit, resolved to an exact binary path where
  it's a CLI (as `document-vs-incumbents-2026-09-25.provenance.json`
  already does for Pandoc/MarkItDown).
- SHA-256 of the fixture manifest and the built binary.

**Reconcile the pin inconsistency for Firecrawl** (HARNESS-MAP §0.4): decide
whether `firecrawl/html-extractor` and `firecrawl/firecrawl` are the same
logical target at different commits, or genuinely different components, and
record that decision in one place (`upstreams.json` is the right home — it
already exists and is the canonical pin list for `competitive/`; extend its
schema to cover `bench/`'s tracks too instead of leaving pins scattered
across provenance files and markdown prose).

**Reconcile the OpenSERP fixture-count mismatch** (17 vs 19,
HARNESS-MAP §0.5) before trusting `openserp/raw/perf/summary.json`'s
aggregate numbers — this is a two-minute `wc -l` check against the source
JSONL files, not a redesign.

## 4. Oracle policy: saved fixtures vs. live

Current state: every measured lane in this audit is saved-fixture replay.
Zero live-query/live-crawl comparisons exist against any incumbent (T6/T7
are unattempted per `PLAN.md`'s own track definitions). This is defensible
for reproducibility but creates a real risk the plan should name explicitly:
**saved fixtures cannot detect upstream HTML-shape drift** — if Google
changes its SERP markup, the pinned OpenSERP oracle and Webfold's parser
could both silently go stale together and the 19/19-exact result would stop
meaning anything without either side re-scraping.

Policy:
- **Default oracle = saved, pinned fixture**, exactly as today. This is the
  regression-detection tier: run on every change, deterministic, no network
  dependency, no rate-limit risk.
- **Add a live-fixture refresh job**, not a live-comparison job: a
  low-frequency (monthly, or on-demand before a paper submission), rate-limited,
  cached job that re-scrapes a small sample of each fixture source (SERP
  HTML, target sites for T2/T3) and diffs the new bytes against the pinned
  fixture's SHA-256. A mismatch doesn't fail CI — it opens a tracked item
  ("fixture N drifted, re-pin or investigate") the way `FAILURE-LEDGER.json`
  already tracks other open boundaries. This catches drift without making
  every CI run dependent on a live network call.
- **T6 (live query) and T7 (crawl/sitemap) stay explicitly out of the
  regression gate.** They're directional health checks, run manually,
  results logged to `FAILURE-LEDGER.json`-style entries, not blocking.
  `CONTRACTS.md`'s own captcha-false-positive caveat is exactly the kind of
  risk that makes live-query results unsuitable as a hard gate.

## 5. The three-column discipline (quality / latency / RSS + baseline)

Per HARNESS-MAP §2, the discipline already exists and is inconsistently
applied:

| Track | Quality | Latency | RSS | Baseline |
|---|---|---|---|---|
| A (HTML vs Firecrawl) | yes | yes | **no** | yes |
| B (documents vs anydoc) | **explicitly absent** | yes | **no** | yes |
| D (DocumentCache) | correctness (byte-identical) | yes | yes | yes |
| E (throughput) | n/a (throughput test) | yes | yes | yes |
| F.7 (Pandoc/MarkItDown) | **explicitly absent** | yes | yes | yes |
| F.8 (OpenSERP) | n/a (exact-match) | yes | **no** | partial |
| OCR (6-way) | yes (CER) | yes | yes | yes |
| T2 Crawl4AI | marker-only | yes | partial (per-process) | yes |
| T3 Steel/Maxun | exact-match | yes | partial (client-only) | yes |

**Rule going forward, REG-1:** every new or re-run track reports all four
columns — quality, latency, RSS, baseline — or explicitly states in its
provenance why one is out of scope (as Track B and F.7 already do
correctly for quality — "conversion success is not a fidelity score" is a
legitimate scope statement, not an omission). The OCR track
(`ocr-vs-incumbents-2026-09-27.json`) is the reference implementation to
copy: CER for quality, median wall-time for latency, `/proc/self/status`
peak for RSS, pdftotext as the explicit baseline. Backfill the missing RSS
columns in Track A and F.8 before adding new tracks — extending coverage on
top of an incomplete column set compounds the gap.

**Whole-stack RSS**, not process-local RSS, for every browser-spawning
incumbent (Crawl4AI, Maxun, Steel, and the planned Playwright/Puppeteer/
Lightpanda lanes). Current sampling (`/usr/bin/time`, client-side polling)
undercounts subprocess trees and short-lived children — the OCR track's
README already discloses this exact limitation for Tesseract's subprocess.
Fix: cgroup-scoped RSS accounting (a cgroup-per-run wrapper around the
existing harness scripts) for every multi-process incumbent, reusing the
`monitor_process_tree.py` sampler already built for the robustness k6
harness rather than writing a new one.

## 6. CI wiring

Current state: zero. Neither `webfold-bench` nor `superdocuments` has a
`.github/workflows/` directory (HARNESS-MAP §7); `webfold`'s own CI
(`ci.yml`, `release.yml`, `supply-chain.yml`) doesn't touch the parity
harnesses at all.

Proposed tiers, matched to the oracle policy in §4:

1. **Fast regression gate (every PR to `webfold` or `webfold-bench`
   touching conversion/extraction/SERP/workflow code):** re-run the
   saved-fixture tracks only (A, B, D, F.7, F.8, OCR, T5 field parity, the
   dynamic-workflow `contract_checks/` conformance script). No browser
   spawn, no network. Target: minutes, not hours. Fail the build on any
   quality-score regression beyond a tracked tolerance band (not a fixed
   0.955 floor — a *regression* gate compares against the last-known-good
   number recorded in the fixture registry, per REG-1's baseline column).
2. **Nightly directional gate:** T2/T3 browser-spawning tracks
   (Crawl4AI, Maxun, Steel) plus the robustness k6 smoke/normal/stability
   profiles (already green — keep them green, alert on regression). Runs in
   a container with the pinned incumbent versions from `upstreams.json`.
   Non-blocking for merge; posts to a dashboard, alerts on regression beyond
   tolerance.
3. **Weekly/pre-publication full run:** everything in tier 1+2, plus the
   currently-stub lanes once built (T4 Maxun, needle, trafilatura/selectolax,
   Playwright/Puppeteer, Lightpanda, Scrapy/Crawlee/Colly), plus the live
   fixture-drift check from §4. This is the tier that should run before any
   `PUBLICATIONS.md` claim citing these numbers is finalized — per
   `PAPER_STYLE.md`'s Submission Bar, a "Measured" claim needs a
   reproducible command and frozen dataset/seed, which tier-3 provides and
   tiers 1–2 don't (tier 2 in particular is explicitly non-blocking/directional).
4. **Full 2-hour soak** — explicitly opt-in (`ALLOW_FULL_SOAK=1`, as already
   built), run only on release branches or before a publication claiming a
   stability number. Never in the default CI path — this matches the
   existing harness's own design, not a new constraint.

Concretely: start with tier 1 (cheapest, highest value, zero new
infrastructure — it's a GitHub Actions job that runs scripts that already
exist and already work). Tier 2 needs a container with the 5 pinned
incumbent binaries built once and cached. Tier 3 and the live-drift check
can wait until tier 1+2 are stable.

## 7. Falsifiable negative controls

The existing suite already has real negative controls in places — these are
the pattern to generalize, not replace:

- **Track C's byte-identical formula-machinery diff** against upstream
  Calamine is a genuine negative control: it proves the Apeiron storage
  swap changed *only* storage, not parsing — a claim that could have been
  falsified by a single differing byte and wasn't.
- **The robustness k6 harness's honestly-red recovery/spike runs** are a
  negative control in the sense that mattered here: the harness was capable
  of reporting failure and did, rather than being tuned until it passed.
- **The tas-media-proxy cold-run** (2.6× *slower* than imgproxy before the
  fix) is the clearest existing example of a result that contradicted the
  desired narrative and was kept rather than discarded.

Generalize this into an explicit control requirement for every new
regression track:

- **A known-bad-input control**: for every quality-scored track, include at
  least one fixture in the corpus that the tool being measured is *expected*
  to fail on (e.g., a malformed-HTML fixture from `real_world_stress.rs`'s
  pathological set, ported into the quality-scored corpus rather than kept
  separate). A track whose known-bad control passes is broken, not good —
  the control validates the scorer, not the tool.
- **A null-comparator run**: for throughput/RSS tracks, include a "tool
  compared against itself" cell (e.g., webfold vs. webfold on an unchanged
  binary) to establish the harness's own measurement noise floor before
  trusting cross-tool deltas. Track E's 2/5-config discrepancy
  (HARNESS-MAP §0.2) is exactly the kind of drift a self-comparison
  baseline would have caught immediately — this is the concrete argument
  for adding it, not a hypothetical.
- **A single-seed ban**: per existing project practice (one random control
  is not a control), every latency/throughput number needs ≥5 independent
  samples with mean±sd reported, not a single run. The existing cold/hot
  7-sample discipline already satisfies this for most tracks; OpenSERP's
  perf lane (3 repeats) is the one place to bring up to the standard.

## 8. Honest status of open rows — carried forward, not resolved here

This plan does not claim to close these; it names what closing each one
requires, per `VALIDATION-BACKLOG.md`'s own priority order:

1. **`full-suite-plain-text-hang`** (FAILURE-LEDGER): the actual `cargo
   test` execution (not the compile-only `--no-run` check in
   `verification/`) hung at `scrape_options::tests::test_plain_text_basic`
   and required Ctrl-C. This blocks trusting *any* full-suite pass/fail
   claim for webfold until reproduced with retained stdout/stderr, a
   timeout wrapper, and a root cause. This is priority 1 in
   `VALIDATION-BACKLOG.md` and should stay priority 1 here — a regression
   suite that can't reliably finish is not a regression suite.
2. **Maxun T3's `.record` ID assertion gap**: fix before publishing any
   Maxun-workflow parity claim stronger than "reaches the same page state."
3. **T4 Maxun**: cheapest open item in the whole matrix — fixtures already
   exist, only the runner invocation is missing.
4. **10 `unmeasured_robustness` items + R1–R11**: the k6 harness now covers
   a meaningful slice of R7/R11/R10 (soak-partial, load, some
   protocol-stress) that the ledger doesn't yet credit — reconcile the
   ledger against `robustness/RESULT-20260915.md` first (a documentation
   fix), then build R1–R6/R8/R9 (malformed input, timeout, retry-storm,
   isolation, cancel, restart-recovery, resource-limits, OOM) as new k6/
   Python fixture-server scenarios following the existing
   `fixture_server.py` pattern.
5. **12 unmeasured peers** (Scrapy, Crawlee, Colly, Playwright, Puppeteer,
   Lightpanda, Heritrix, Wayback Machine, Common Crawl, trafilatura,
   selectolax, WeasyPrint) plus needle: build in the order given in
   PARITY-MATRIX.md's per-incumbent sections — trafilatura/selectolax
   first (cheapest, reuses Track A's corpus as-is), Scrapy/Crawlee/Colly
   next (reuses T2's protocol), Playwright/Puppeteer/Lightpanda after that
   (reuses T3/Steel's protocol), Heritrix3's timed comparison once host
   resourcing is fixed, needle last (it has no incumbent pin at all yet —
   that's a prerequisite, not a benchmark task).
6. **Track E's 2/5-config discrepancy**: do not cite the current
   "26,646,157 docs/s / 1,112×" headline number in any paper draft until
   `STRUCTURED-CONVERSION.md` is regenerated from the current
   `document-throughput-2026-09-25.json` or the JSON is regenerated to match
   the prose — whichever one is authoritative needs to be determined by
   re-running the harness once, not by editing either file to match the
   other.

No claim in this plan should be read as "these numbers are wrong" — most of
the underlying measured data in `webfold-bench` is real, cross-checkable,
and honestly caveated by the people who built it. The gaps are consistency
and coverage, not fabrication.

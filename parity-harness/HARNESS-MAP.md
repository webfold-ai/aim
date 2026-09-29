# HARNESS-MAP.md — Webfold Parity & Regression Harness Inventory

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

Scope: every harness, contract check, and test suite that exists today under
`webfold-bench/bench/` (including `competitive/`), `webfold/tests/`, and
`superdocuments/tests/`, as of 2026-09-29. This is a read-only inventory — no
harness was re-executed to produce this document. Every row is grounded in a
file path, an mtime or an embedded timestamp, and (where the source states
one) an exact number. Where a claim in source prose could not be reconciled
against the raw data file it cites, that is flagged explicitly rather than
repeated as fact (§0).

## 0. Cross-cutting evidence-integrity findings

These surfaced during the audit itself — none of the source docs listed them
this way. They are the load-bearing findings for PARITY-MATRIX.md and
REGRESSION-PLAN.md.

1. **The task brief's "~333-test suite" for `webfold/tests/` does not match
   what's on disk.** `grep -rc '#\[test\]' webfold/tests/` = **40** (31 in
   `firecrawl_compat.rs`, 9 in `real_world_stress.rs`). Repo-wide
   (`src/**` + `tests/`) = **396**. Neither number is 333. (§3)
2. **Track E's headline throughput table in `STRUCTURED-CONVERSION.md`
   diverges from its own cited raw-data file** for 2 of 5 configs. The
   document's "26,646,157 docs/s, 1,112× faster than anydoc"
   (`webfold_fold_byhash`, 64 workers, high_repeat) does not reproduce from
   `results/document-throughput-2026-09-25.json`, whose actual value at that
   cell is **19,778,830.95 docs/s** (~826× vs. anydoc, not 1,112×).
   `webfold_nofold` diverges similarly at all four worker counts. The other
   three configs (`webfold_fold_identity`, `webfold_streaming`, `anydoc`)
   match exactly. (§2, Track E)
3. **Two `results/` tracks have no paired `.provenance.json`**, unlike every
   other track: `serp-vs-openserp-2026-09-25.json` and
   `ocr-vs-incumbents-2026-09-27.json`. Neither records a git commit, rustc
   version, or fixture SHA-256 as structured data — only as free prose
   elsewhere. (§2)
4. **Firecrawl is pinned to two different commits in two different
   harnesses** that are never reconciled against each other in one place:
   `bench/` Track A pins `firecrawl/html-extractor @
   0a2b7432a20e356c2254f17e1b0acb2e79d88917`; `bench/competitive/firecrawl_maxun`
   (T1) pins `firecrawl/firecrawl @ 51bdd34f1ae5983dde2fedb66a867e048d0886d5`
   with a Go module `replace` to `JohannesKaufmann/html-to-markdown`. These
   may be legitimately different components of the same upstream project,
   but nothing in either repo says so explicitly.
5. **OpenSERP parity is run three times in three places** with an
   unreconciled fixture-count mismatch: `competitive/openserp/` (19 fixtures,
   T5 field parity + perf), `bench/serp-vs-openserp-2026-09-25.json`
   (webfold-side only, 19 fixtures, no OpenSERP-side numbers co-located), and
   `competitive/openserp/raw/perf/summary.json` (aggregates **17** fixtures
   while every other OpenSERP artifact uses 19 — unexplained).
6. **`FAILURE-LEDGER.json` and `VALIDATION-BACKLOG.md` are stale relative to
   the `robustness/` k6 harness that was built after they were written.**
   Both state k6 was never run (`k6-load-not-run`, backlog row R11). In fact
   `robustness/results/` holds 10 real dated run directories
   (2026-09-15T04xx and T09xx UTC, two batches) with real pass/fail data:
   smoke/normal/stability pass cleanly in the post-fix batch, recovery and
   spike still fail their dropped-iteration/latency thresholds (openly
   reported, not hidden), and the 2-hour full soak was never run
   (`ALLOW_FULL_SOAK` opt-in never exercised). (§1, §5, §6)
7. **`contract_checks/run_workflow_contracts.py` and both `needle/` scripts
   are real, complete, runnable code with zero retained execution
   evidence.** No output file exists for either. (§1)
8. **Track A's provenance discloses a dirty build**:
   `html-rust-cold-hot-2026-09-24.provenance.json` records 6 uncommitted
   files in the webfold repo and 8 in the bench repo at measurement time —
   the commit hashes alone do not fully pin what binary was measured.
9. **`superdocuments/tests/` contains no test code, only fixtures.** The 125
   actual `#[test]` functions live in `superdocuments/src/`. None of them
   compare against any named incumbent crawler/scraper — that comparison is
   explicitly delegated to `webfold-bench` per `superdocuments/README.md`. (§4)
10. **`FAILURE-LEDGER.json` has zero entries marked resolved.** All 19 items
    (9 in `entries` + 10 in `unmeasured_robustness`) are open as of the
    2026-09-15 evidence cut. (§5)
11. **No CI wiring exists for any parity/regression harness.** `webfold/`
    itself has `.github/workflows/{ci.yml,release.yml,supply-chain.yml}` (its
    own crate CI — unit tests, release, supply-chain scanning), but
    `webfold-bench/` and `superdocuments/` have **no** `.github/` directory
    at all. Every number in this document was produced by a human/agent
    running a script by hand, not by a scheduled or triggered job.

## 1. `webfold-bench/bench/competitive/` — the 8-track parity program

Governing docs: `CONTRACTS.md` (2 contracts — SERP normalization, dynamic
workflow), `PLAN.md` (8 tracks T1–T8, Astra-reviewed, `plan_sha256` recorded
in `PLAN-REVIEW.json`), `upstreams.json` (5 pinned peer commits),
`RESULTS.md`/`RESULTS.json` (`status: "PARTIAL_DIRECTIONAL_RESULTS"`,
`strict_all_front_dominance: false`), `RECORDING-STATUS.md` (marketing demo
evidence, 13 "missing recording faces" p1–p13), `TECHNOLOGIES.md` (extends
the peer map to 12 more tools, all explicitly "not run in this programme").

Pinned upstream revisions (`upstreams.json`):

| Peer | Pinned commit |
|---|---|
| `getmaxun/maxun` | `5b946a3d7c0676e53da92900c311e5ab21af4772` (`maxun-core@0.0.38`) |
| `karust/openserp` | `29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9` |
| `unclecode/crawl4ai` | `862f6bccb9c063f49b9d42701baa0eea17a4993f` (pip `0.9.3`) |
| `firecrawl/firecrawl` | `51bdd34f1ae5983dde2fedb66a867e048d0886d5` |
| `steel-dev/steel-browser` | `2b41124d8e2953b0afe355c534e3c9aa71edae26` |

| Name | Tests | Pinned tool + version | Results location | Last run | Evidence status |
|---|---|---|---|---|---|
| T5 SERP field parity | Replays 19 saved OpenSERP HTML fixtures (6 engines × 4 classifications) through Webfold's `serp` parser, diffs against OpenSERP's own oracle output | OpenSERP `29c7b0f...` | `openserp/raw/openserp-oracle.jsonl`, `openserp/raw/webfold-serp-normalized.jsonl`, `openserp/summary.json` | mtime 15 Sep 00:47 (raw), 25 Sep 17:06 (summary regen) | **MEASURED** — 19/19 exact |
| T5 SERP in-process perf | Custom Go driver times OpenSERP's real `ParseHTML` vs Webfold's `serp::normalize` on identical bytes, 3 repeats/fixture | OpenSERP `29c7b0f...`, Go deps pinned in `go.sum` | `openserp/raw/perf/{webfold-serp-perf.jsonl,openserp-perf.jsonl,summary.json}` | mtime 25 Sep 17:06 | **MEASURED** — 4.7× median ratio, 1.31ms vs 5.64ms geomean. `openserp/summary.json` top-level `status` field self-contradicts its own `performance` field (stale enum) |
| T2 local-HTTP crawl (Crawl4AI) | 5×50-page matched blocks, page-marker smoke check + throughput + RSS, 4 concurrent | Crawl4AI `862f6bcc...` / `0.9.3`, Playwright Chromium `138.0.7204.23` | `crawl4ai/raw/t2-block-{01..05}-{crawl4ai,webfold}.json`, `crawl4ai/summary.json`, `crawl4ai/REPORT.md` | mtime 15 Sep 00:35–00:49 | **MEASURED, DIRECTIONAL** — 250/250 markers both arms; median ratio 11.74× (range 8.72×–17.40× across 5 blocks); self-labeled `DIRECTIONAL_T2_ONLY` |
| T1 saved-HTML component timing (Firecrawl) | ns-precision timing of HTML→Markdown conversion only, no network | Firecrawl `51bdd34f...`, Go `html-to-markdown` module | `firecrawl_maxun/raw/{firecrawl,webfold}-t1-component.json`, `summary.json` | mtime 25 Sep 17:07 | **MEASURED, COMPONENT ONLY** — 33.69× ratio (15,475ns vs 521,299ns); Firecrawl output leaks nav/footer text, Webfold's table is less complete — quality tradeoff disclosed, not adjudicated |
| T3 Maxun-core dynamic workflow | 3-step click→extract via real `maxun-core@0.0.38` Interpreter, 5 cold runs | Maxun `5b946a3d...` | `firecrawl_maxun/raw/maxun-t3.json`, `raw/maxun-runs/run-{1..5}.log` | Embedded 15 Sep 01:09–01:10 | **MEASURED, CORE ONLY** — 5/5 exact `Page 2`, median 6.08s, RSS 214,120 KiB. Only the extraction-interpreter core, not the full Maxun app/service |
| T3 Webfold dynamic workflow (new contract arm) | Same fixture/contract via `webfold workflow` CLI+MCP | n/a | `firecrawl_maxun/raw/webfold-t3-workflow.json` | mtime 15 Sep 02:06 | **MEASURED, CONFORMANCE ONLY** — 5/5 reach `Page 2`, median 7.92ms p95 15.92ms. FAILURE-LEDGER flags this status-only: `.record` ID assertion failed/absent |
| T3 Webfold headless (superseded arm) | Older generic headless extraction, no click | n/a | `firecrawl_maxun/raw/webfold-t3-headless.txt` | mtime 15 Sep 01:11 | **REAL, FAILING** — output stuck at `Page 1`, never triggers the click |
| T4 Maxun structured-field extraction | `scrapeList` schema extraction vs `gold.json` | Maxun `5b946a3d...` | none — no `raw/maxun-t4*.json` exists anywhere | — | **STUB — never run.** Fixtures exist, well-formed, no runner invocation found |
| T3/T8 Steel cold session | Cold create-session→navigate→click→wait→extract, 5 runs | Steel `2b41124d...`, Chromium `149.0.7827.102` | `steel/raw/t3-cold.json` | mtime 15 Sep 01:05 | **MEASURED** — 5/5 exact, median 1,542.52ms p95 1,931.75ms |
| T3/T8 Steel warm session | Same workflow, persistent session | Steel `2b41124d...` | `steel/raw/t3-warm.json` | mtime 15 Sep 01:05 | **MEASURED** — 5/5 exact, median 204.65ms |
| T8 Steel quick actions | `/v1/scrape`, `/v1/screenshot`, `/v1/pdf` HTTP status+bytes+latency+client RSS | Steel `2b41124d...` | `steel/raw/{scrape,screenshot,pdf}.{json,bin,time}` | mtime 15 Sep 01:05 | **MEASURED** — all HTTP 200. `summary.json` flags client RSS ≠ whole-stack peak |
| T8 Webfold capability probe | 8 MCP tools + 3 raw CDP JSON-RPC methods against Webfold's own headless CDP server (self-probe, not a peer) | n/a — binary SHA-256 pinned, built from "existing dirty Fold build" | `capabilities/probe.py`, `capabilities/results/20260914T143253Z/`, `capabilities/summary.json` | embedded 2026-09-14T14:32:53Z | **MEASURED** — 5/8 probed MCP tools EXPOSED, 3 NOT_EXPOSED (`extract_structured`,`sitemap_map`,`crawl_start`); CDP `Browser.getVersion` responds, `Page.printToPDF`/`Page.captureScreenshot` both UNSUPPORTED (`-32601`) |
| Dynamic workflow contract conformance | 13+ CLI/MCP cases: compact `steps` form, Maxun `where`/`what` form, 4 negative cases, null/order semantics, MCP transport variants | n/a (self-conformance vs `CONTRACTS.md`) | Script `contract_checks/run_workflow_contracts.py` (22KB, real); default output `workflow-contract-evidence.jsonl` **does not exist** | script mtime 15 Sep 09:06 | **STUB — script real, zero retained output** |
| CDP robustness k6 load | 6 profiles (smoke/normal/spike/recovery/stability/full-soak) against real `webfold headless serve`, fault-injected Python fixture server | k6 `v1.7.1` (vendored, SHA-256 checksummed) | `robustness/results/<UTC>-<profile>/{summary.json,run.json,raw-k6.json,...}`, `robustness/RESULT-20260915.md` | two batches, 2026-09-15T04xx and T09xx UTC | **MEASURED, MIXED** — post-fix batch: smoke 14/14, normal 214/214, stability 301/301 all pass (p95 528–642ms); recovery 249/93 dropped and spike 314/66 dropped **still fail** their thresholds (honestly reported); full-soak never run |
| Build verification (compile-only) | `cargo test --lib --no-run` after patching a vendored `ruler` dep to strip missing modules | n/a | `verification/build.log` (407KB), `verification/build-provenance.json`, `verification/ruler-layout-only.patch` | started 2026-09-14T23:05:20Z, 88.013s elapsed | **MEASURED, exit_code 0 — compile only.** Actual test *execution* is separately recorded as hung (`full-suite-plain-text-hang`, §5) — this file does not contradict that, it only proves the code compiles |
| NEEDLE live-search reference | Planned: pipe NEEDLE top-5 URLs through `webfold scrape`, compare nDCG@5 vs engine snippets, 5 verticals × 3 engines | **No pin found anywhere** — only a marketing article URL cited | Would write `needle/RESULTS.json` — does not exist. `needle/REPORT.md` table is 15 cells, every one literally `tbd` | doc mtime 26 Sep 23:03 | **STUB — never run.** Both scripts (`pipeline_webfold.py`, `compare.py`) are real, complete, unexecuted |
| Firecrawl full-stack API/eval | Full Firecrawl API/eval-suite comparison | Firecrawl `51bdd34f...` | none | — | **BLOCKED** — `RESULTS.json`: "Restricted official eval surface; no authorized credentials" |

## 2. `webfold-bench/bench/` (non-`competitive/`) — Tracks A–F

| Track | What it tests | Pinned tool + version | Results location | Last run | Evidence status |
|---|---|---|---|---|---|
| A — offline HTML vs Firecrawl `html-extractor` | 54 HTML fixtures (52 with quality assertions): quality score, expected-line coverage, forbidden-string absence, hot/cold latency | `firecrawl/html-extractor @ 0a2b7432a20e356c2254f17e1b0acb2e79d88917` | `results/html-rust-cold-hot-2026-09-24.json` (108 rows) + `.provenance.json`, `results/html-fixture-sha256-2026-09-24.txt` | mtime 24 Sep 18:23–18:29 | **MEASURED** — Webfold 0.955 mean quality / 119/121 expected-lines / 80/90 forbidden-absent vs Firecrawl 1.000/121/121/90/90; hot ratio ~5.0×. Provenance discloses 6 (webfold) + 8 (bench) uncommitted files at measurement time |
| B — 45 document fixtures vs `firecrawl/anydoc` | Conversion success + hot/cold latency, DOCX/PPTX/XLSX/XLS/XLSB/ODS/ODT/EPUB/RTF/CSV | `firecrawl/anydoc @ 261fc257d17c3eab0f673be31c408fd9fdc2171a` | `results/document-rust-cold-hot-2026-09-24.json` (90 rows) + `.provenance.json` (4 repo commits + 8 SHA-256s pinned) | mtime 24 Sep 19:10–19:11 | **MEASURED, quality column explicitly absent by design** — "conversion success is not a fidelity score." Ratio ~5.6× hot |
| C — Calamine reader fork (Apeiron storage swap) | Sheet-name/range-bounds/cell-digest correctness + hot/cold latency, upstream vs Apeiron-patched fork | `tafia/calamine @ 0af05f4f6030351e3b8a999ea0810c8618368776` | `results/calamine-apeiron-cold-hot-2026-09-24.json` (34 rows) + `.provenance.json` | mtime 24 Sep 19:22–19:24 | **MEASURED** — 17/17 (all-formats corpus) and 12/12 (XLSX/XLSB-only) output digests match; deltas small, doc states explicitly "does not establish a general performance win." Byte-identical formula-machinery diff vs upstream confirmed separately |
| D — `DocumentCache` streaming fold | 17 fixtures, cold/warm timing + peak RSS vs `convert_bytes` baseline | n/a (internal, `firecrawl/anydoc` pin carried in provenance for corpus lineage) | `results/document-cache-cold-hot-2026-09-25.json` (17 rows) + `.provenance.json` | mtime 24 Sep 22:14–22:18 | **MEASURED** — warm speedup 3.5×–11.8×, peak RSS 3.03–3.54 MB, cold-path *regression* on tiny files disclosed honestly |
| E — sustained throughput under concurrent load | 5 configs × 2 workloads × 4 concurrency levels, throughput + peak RSS | `firecrawl/anydoc @ 261fc257...` (baseline) | `results/document-throughput-2026-09-25.json` (40 rows) + `.provenance.json` | mtime 25 Sep 12:35–12:36 | **MEASURED, but headline narrative in `STRUCTURED-CONVERSION.md` diverges from this file for 2/5 configs** — see §0.2 |
| F.7 — webfold vs Pandoc 3.1.11.1 + MarkItDown 0.1.8 | 17-fixture corpus, subprocess-per-call, throughput + peak RSS + error_count | Pandoc `3.1.11.1` (apt), MarkItDown `0.1.8` (`uv tool install`) — versions pinned in provenance `tool_resolutions` | `results/document-vs-incumbents-2026-09-25.json` (12 rows) + `.provenance.json` | mtime 25 Sep 15:25–15:29 | **MEASURED, fully cross-checked** — all 12 rows match doc exactly. Quality explicitly declared out of scope |
| F.8 — webfold vs OpenSERP (in-process) | 19 fixtures across 6 SERP engines, bytes/min_ns per fixture | `karust/openserp @ 29c7b0f...` | `results/serp-vs-openserp-2026-09-25.json` — **no `.provenance.json`** | mtime 25 Sep 16:47 | **MEASURED, webfold-side only.** No rustc/commit/fixture-hash recorded as structured data; OpenSERP-side numbers live in a third file in a different repo path |
| F.9 — webfold vs Firecrawl converter (re-measurement) | Single comparison row, ns + memory | Firecrawl (unspecified commit in this row) | No standalone JSON/provenance found — number exists only in `STRUCTURED-CONVERSION.md` prose | — | **MEASURED but not backed by a discoverable raw-data artifact.** Doc itself flags the *prior* T1 run's 33.69× as "a coincidence of warmer caches" — this F.9 re-run reports 19.3× as the corrected number |
| OCR vs 6 incumbents (superdocuments) | 8 fixtures × 6 tools (`superdocuments_native/ocr`, `tesseract_direct`, `pdftotext`, `pandoc`, `markitdown`): CER, wall time, peak RSS | Tool versions in `.md` prose only: `superdocuments v0.8.1`, `Transcode d8dc8ea` | `results/ocr-vs-incumbents-2026-09-27.{json,md,prom}` — **no `.provenance.json`** | `timestamp_unix: 1790512174` (embedded) | **MEASURED, three-column discipline present (CER/latency/RSS)** — e.g. scanned-fuzzy.pdf: superdocuments_ocr CER 0.023 vs pdftotext CER 0.628. No git commit/rustc recorded structurally, unlike every other track |
| "Other requested upstreams" (calamine benches, anydoc private judge, 4 company-search suites) | n/a | n/a | n/a | — | **explicitly not attempted**, listed honestly rather than omitted. One item (`company-funding@6949eee`) flags an upstream integrity failure unrelated to Webfold |
| tas-media-proxy vs imgproxy (unrelated to crawler, same repo) | Cache-matched cold/hot k6, 100 real DIV2K images | k6 `v0.54.0` | `tas-media-proxy-cold-hot-2026-09-20{,-post-fix}.md` | mtime 20 Sep 01:39, 12:13 | **MEASURED, self-correcting** — first run showed tas-media-proxy 2.6× slower cold than imgproxy; a build-fix re-run flips it to ~1.1× faster. Both runs kept, not just the flattering one |

## 3. `webfold/tests/` — Rust integration-test suite

| File | `#[test]` count | Purpose | Named incumbent(s) | Fixtures | Live-network vs replay |
|---|---:|---|---|---|---|
| `firecrawl_compat.rs` | 31 | HTML→Markdown parity vs Firecrawl's Go handler tests (headings/emphasis/code/links/lists/tables/entities), sanitization, template dedup, adversarial malformed HTML | Firecrawl only | None — all HTML is inline Rust string literals | Pure in-process replay, no network |
| `real_world_stress.rs` | 9 | Stress/throughput on synthetic site-archetype HTML (docs/news/wiki/ecommerce/forum) + pathological inputs | None | None — domains are fabricated (`example.com`, `wiki.example.org`, etc.), despite the filename | Pure in-process replay, no network |

Repo-wide: **396** `#[test]` functions (`tests/`: 40, `src/**`: 356). The
task brief's "~333 tests" does not match either number (§0.1).

`firecrawl_compat.rs` pins Firecrawl to a **local absolute path on a third
party's machine** (`/home/socol/Workspace/firecrawl/...`), not a commit SHA
or tag — no way to re-diff against upstream if Firecrawl's behavior changes.
Both files were introduced in a single commit `6b8480a` (2026-09-29,
same-day as this audit) bundled with an unrelated repo-wide rename — no
iteration history exists for either file. The repo's one fixture file
(`fixtures/firecrawl_maxun_t3_dynamic.html`) is consumed by a `src/workflow.rs`
unit test, not by anything in `tests/`, despite the filename.

## 4. `superdocuments/tests/` — fixtures only, tests live in `src/`

`tests/` contains exactly one entry: `fixtures/` (8 PDF fixtures + expected
text + a generator script `make_adversarial.py`, all dated 27 Sep 2026). No
Rust/Python test files exist in `tests/` itself.

| `src/` file | `#[test]` count |
|---|---:|
| `markdown.rs` | 35 |
| `pdf/mod.rs` | 19 |
| `html/extract.rs` | 16 |
| `pdf/geometry.rs` | 12 |
| `document.rs` | 10 |
| `pdf/page_walker.rs` | 9 |
| `pdf/acroform.rs` | 6 |
| `graph.rs` | 5 |
| `html/mod.rs` | 4 |
| `pdf/transcode_populator.rs` | 4 |
| `xlsx.rs` | 2 |
| `pdf/parser/mod.rs` | 2 |
| `pdf/parser/inflate.rs` | 1 |
| **Total** | **125** |

None of the 125 tests compare against any named incumbent (Firecrawl,
Crawl4AI, Maxun, OpenSERP, Steel, etc.) — grepped repo-wide, only two hits,
both non-comparative: a README pointer to `webfold-bench` as where
competitive runs happen, and a design-lineage doc-comment attribution in the
PDF parser. Fixture `README.md` reports a real smoke measurement (not a
corpus benchmark): Tesseract matched 22/22 characters (CER 0), end-to-end OCR
3.13s on one page. The Tesseract-dependent integration test is `#[ignore]`d
by default.

## 5. `FAILURE-LEDGER.json` — 19 open items, 0 resolved

`webfold-bench/bench/competitive/FAILURE-LEDGER.json`, evidence cut
2026-09-15. Status vocabulary has no "resolved" state — every entry below is
currently open.

**`entries` (9):**

| id | status |
|---|---|
| `standalone-build-missing-ruler-modules` | BLOCKED |
| `canonical-binary-dirty-fold-dependency-patches` | BOUNDARY |
| `bedrock-htmlfold-enospc` | BLOCKED |
| `wayback-http-429` | BLOCKED |
| `heritrix-host-constraints` | BLOCKED_THEN_MEASURED_LOOPBACK |
| `maxun-fixture-status-only` | DIRECTIONAL |
| `openserp-public-regression-corpus` | CONFORMANCE |
| `full-suite-plain-text-hang` | FAILURE_RECORDED |
| `k6-load-not-run` | UNMEASURED (stale — see §0.6) |

**`unmeasured_robustness` (10, all UNMEASURED):** `malformed-inputs`,
`timeouts`, `retry-storm`, `isolation`, `cancel`, `restart-recovery`,
`soak-stability`, `resource-limits`, `oom-behaviour`, `protocol-stress`.

## 6. `VALIDATION-BACKLOG.md` — open items

**Robustness backlog R1–R11** (11 rows, "no retained result in this
programme" as written — R7/R11 now partly stale per §0.6): malformed inputs,
per-request/job timeout, retry-storm, tenant isolation, cancellation,
restart/recovery, soak, resource limits, OOM behavior, MCP/CDP protocol
stress, k6 load profile.

**"Missing recording faces" p1–p13** (from `RECORDING-STATUS.md`): p1
Bedrock `htmlfold` vs WeasyPrint (BLOCKED, ENOSPC build failure), p2 PDF→MD
(UNVERIFIED), p3 headless nav/DOM/CDP (PARTIAL), p4 CDP screenshot/print
(UNSUPPORTED, confirmed `-32601`), p5 sitemap map (UNVERIFIED), p6
batch/streaming crawl (UNVERIFIED), p7 social routes (UNVERIFIED), p8
proxy/FlareSolverr (UNVERIFIED), p9 SEO/structured/brand/diff (UNVERIFIED),
p10 change watch (UNVERIFIED), p11 RSS/Atom/JSON Feed (PLANNED), p12
Office/OCR (PLANNED), p13 standalone `pdfcn`/`htmlfold` (UNVERIFIED).

**"Fair peer extensions"** — 12 peers explicitly marked UNMEASURED pending a
matched run: Scrapy, Crawlee, Colly, trafilatura, selectolax, Playwright,
Puppeteer, Lightpanda, Heritrix, Wayback Machine, Common Crawl, WeasyPrint.

**Priority order (verbatim, 1→5):** (1) reproduce the full-suite hang with
retained stdout/stderr and resolve the Maxun ID-fixture boundary before
publishing parity; (2) finish the k6 harness for timeout/cancel/isolation/
restart/resource-limit; (3) run independent-gold T1–T4 quality + whole-stack
process-tree memory for peers already measured; (4) complete p2/p3/p4/p5/p6/
p7/p8/p9/p10 with current launchers; (5) add the 12 unmeasured peers,
preserving `UNMEASURED` where a prerequisite is absent.

## 7. CI wiring status

| Repo | `.github/workflows/` | Covers parity/regression benches? |
|---|---|---|
| `webfold` | `ci.yml`, `release.yml`, `supply-chain.yml` | No — crate-level unit tests/release/supply-chain only |
| `webfold-bench` | none | No CI exists |
| `superdocuments` | none | No CI exists |

No harness in this inventory runs on a schedule or a trigger. Every number
in this document was produced by a manual invocation.

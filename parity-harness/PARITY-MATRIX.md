# PARITY-MATRIX.md — Per-Incumbent Parity State

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

Grounded in the inventory in [HARNESS-MAP.md](./HARNESS-MAP.md). "Lane"
means a distinct, currently-existing comparison harness with real measured
output (not a plan or a stub). Every number here traces to a file path in
HARNESS-MAP.md — none are re-derived or estimated in this document.

## Firecrawl

**Lanes that exist:**
- HTML→Markdown *rendering* parity: `webfold/tests/firecrawl_compat.rs`, 31
  hardcoded-string tests, ported (unpinned) from Firecrawl's Go handler
  tests.
- Component-timing parity (T1): `bench/competitive/firecrawl_maxun/`, pinned
  `firecrawl/firecrawl @ 51bdd34f...`. Measured: 15,475ns vs 521,299ns
  (33.69× ratio), quality tradeoff disclosed (Firecrawl leaks nav/footer
  text; Webfold's table output is less complete).
- Corpus-scale quality+speed parity (Track A): `bench/results/html-rust-cold-hot-2026-09-24.json`,
  pinned `firecrawl/html-extractor @ 0a2b7432a...` (a *different* commit from
  the T1 lane — see HARNESS-MAP §0.4). 54 fixtures, Webfold 0.955 mean
  quality vs Firecrawl's 1.000, ~5.0× hot-speed ratio.
- Re-measurement (F.9, `bench/`): single-row, 19.3× ratio, no standalone
  artifact file.

**What's missing:**
- A single reconciled Firecrawl pin. Three lanes, three different commit
  references, never cross-checked against each other.
- Any coverage of Firecrawl's actual crawl/scrape/map/search/extract HTTP
  API — every existing lane is markdown-*rendering* only, in-process,
  no network. `RESULTS.json`'s `blocked.firecrawl_full_stack` entry
  confirms: "Restricted official eval surface; no authorized credentials."
- Independent-gold quality scoring (VALIDATION-BACKLOG priority 3) — Track A
  has a quality score but it's self-graded against hand-authored expected
  fixtures, not an external judge.
- RSS/memory column anywhere in the Firecrawl lanes.

**What a full parity harness needs:** one pinned Firecrawl commit used by
every lane that claims to test "Firecrawl" (or an explicit note that
`html-extractor`/`firecrawl` are distinct components with independent pins);
a self-hosted Firecrawl instance to exercise the actual API surface (scrape/
crawl/map/extract endpoints) under the same fixture corpus already built for
Track A/B; an independent-gold judge (not hand-authored expected strings) for
the quality column; RSS peak alongside the existing latency numbers.

## Crawl4AI

**Lane that exists:** T2 matched local-HTTP crawl,
`bench/competitive/crawl4ai/`, pinned `unclecode/crawl4ai @ 862f6bcc...`
(`0.9.3`), Playwright Chromium `138.0.7204.23`. 5×50-page blocks, 250/250
page-marker smoke checks both arms, median throughput ratio 11.74× (range
8.72×–17.40× across 5 blocks), RSS sampled per-block (e.g. block-01: Crawl4AI
120,124 KiB vs Webfold 27,284 KiB).

**What's missing:**
- Independent content-quality scoring — the "quality gate" is a marker
  smoke check (does the expected string appear), not a fidelity score.
  `summary.json` self-labels this `DIRECTIONAL_T2_ONLY`.
- RSS is `/usr/bin/time` per-process, not whole-process-tree peak (Crawl4AI
  spawns a browser subprocess tree).
- T1/T3/T4/T6/T7 coverage against Crawl4AI is absent — only T2 (batch crawl)
  is measured.

**What a full parity harness needs:** the existing 50-page fixture corpus
and matched-block protocol are reusable as-is; add a quality judge (LLM or
rule-based) over the extracted markdown, not just marker presence; switch to
cgroup or process-tree RSS sampling; extend the same harness to Crawl4AI's
structured-extraction mode (its analog of T4) since webfold's structured
extraction MCP tool (`extract_structured`) is already known not-exposed per
the T8 capability probe — that gap needs to be closed before T4 parity is
even possible.

## Maxun

**Lanes that exist:** T3 dynamic workflow, `bench/competitive/firecrawl_maxun/`,
pinned `getmaxun/maxun @ 5b946a3d...` (`maxun-core@0.0.38`). Maxun-core arm:
5/5 runs reach `Page 2`, median 6.08s, RSS 214,120 KiB — core interpreter
only, not the full Maxun app/service. Webfold's matching contract arm: 5/5
reach `Page 2`, median 7.92ms — but FAILURE-LEDGER's `maxun-fixture-status-only`
entry flags this as status-only, since the `.record` ID assertion "failed/was
absent."

**What's missing:**
- T4 structured-field schema extraction against Maxun is a **stub** — fixture
  and gold file exist (`fixtures/maxun_t4_schema.json`), no runner was ever
  invoked, no output file exists anywhere.
- Record-level field parity in T3 itself (the ID assertion gap above) means
  even the one measured lane doesn't establish full extraction parity, only
  navigation-state parity.
- Full Maxun application/service (as opposed to `maxun-core` library) is
  never exercised.

**What a full parity harness needs:** fix the `.record` ID assertion so T3
actually asserts on extracted record identity, not just page-navigation
status; execute the already-authored T4 runner against the existing
`maxun_t4_schema.json`/`gold.json` fixtures — this is the cheapest win in
the whole matrix, the fixtures already exist; add RSS/latency baseline
columns to T4 once it runs.

## OpenSERP

**Lanes that exist:** the most complete pairing in the whole program. T5
field parity (`bench/competitive/openserp/`): 19/19 exact across 6 engines ×
4 classifications, pinned `karust/openserp @ 29c7b0f...`. T5 in-process perf
(same dir): 4.7× median ratio (1.31ms vs 5.64ms geomean), custom Go driver
built specifically because upstream has no bench functions. A third copy
exists at `bench/results/serp-vs-openserp-2026-09-25.json` (webfold-side
only, same 19-fixture set).

**What's missing:**
- Deduplication. Three locations measure overlapping things with different
  degrees of completeness, and one sub-artifact
  (`openserp/raw/perf/summary.json`) reports **17** fixtures where every
  sibling artifact reports 19 — unresolved.
- `.provenance.json` for the `bench/results/serp-vs-openserp-2025-09-25.json`
  copy — the only OpenSERP artifact without one.
- Live-query parity (T6) — everything measured is saved-fixture replay, none
  is a live search-engine query.
- Adversarial/captcha classification robustness — `CONTRACTS.md` itself
  warns "a broad captcha marker can false-positive on ordinary content."

**What a full parity harness needs:** collapse to one canonical OpenSERP
lane (recommend `bench/competitive/openserp/` since it's the most complete)
and delete or clearly subordinate the duplicate in `bench/results/`;
reconcile the 17-vs-19 fixture-count discrepancy before trusting the perf
numbers; add a small live-query sample (rate-limited, cached) for T6 since
saved fixtures alone can't detect upstream HTML-shape drift.

## Steel

**Lanes that exist:** the second-most-complete pairing. T3 cold session
(`bench/competitive/steel/`): 5/5 exact, median 1,542.52ms. T3 warm session:
5/5 exact, median 204.65ms. T8 quick actions (`/v1/scrape`, `/v1/screenshot`,
`/v1/pdf`): all HTTP 200, with byte counts, wall time, and client RSS
recorded per action. Pinned `steel-dev/steel-browser @ 2b41124d...`, local
Chromium `149.0.7827.102`.

**What's missing:**
- Independent dynamic-rendering quality judge — `summary.json` flags this
  explicitly as unmeasured.
- Whole-stack memory — client RSS (11,952–12,176 KiB) is explicitly *not*
  browser process-tree/cgroup peak.
- Cost — explicitly `UNMEASURED`.

**What a full parity harness needs:** this lane's protocol (cold+warm
session split, exact-match extraction assertions) is the template to copy
for Playwright/Puppeteer/Lightpanda below — it just needs cgroup RSS and a
rendering-fidelity judge added on top of what's already built.

## Scrapy, Crawlee, Colly

**Lanes that exist:** none. `TECHNOLOGIES.md` and
`VALIDATION-BACKLOG.md`'s "fair peer extensions" table list all three as
explicitly UNMEASURED, "adapters in progress" per `README.md`.

**What's missing:** everything — no fixture run, no pin, no adapter code
found in this audit's scope.

**What a full parity harness needs (all three, same shape — batch
crawl frameworks, not single-page renderers):** a pinned commit each; reuse
the existing T2 local-HTTP 50-page fixture corpus and matched-block protocol
verbatim (it's framework-agnostic); a Python/Go driver analogous to
`crawl4ai/scripts/run_crawl4ai_job.py`; throughput + cgroup RSS + a
quality judge, following the T2 template exactly.

## Playwright / Puppeteer

**Lanes that exist:** none directly — Playwright appears only as the
*browser engine underneath Crawl4AI* (`138.0.7204.23`), not as a standalone
comparison target. Puppeteer is unmeasured. `TECHNOLOGIES.md` lists both as
"not run in this programme."

**What's missing:** a standalone driver-level comparison (raw
Playwright/Puppeteer script vs `webfold headless`/`webfold workflow`) on the
same dynamic-workflow fixture already used for Steel/Maxun T3.

**What a full parity harness needs:** pin each to a specific npm version;
reuse the T3 fixture (`t3_dynamic.html`, click→extract, gold `Page 2` +
record IDs) verbatim — it's already framework-agnostic since Steel and Maxun
both run against it; measure cold+warm session timing exactly like the Steel
lane; this is close to a copy-paste of the Steel harness with a different
driver script.

## Lightpanda

**Lanes that exist:** none. Listed in `TECHNOLOGIES.md` as unmeasured.

**What's missing:** everything, including a decision on what Lightpanda's
niche (low-memory headless) implies for the comparison — its selling point
is RSS, not feature parity, so a parity harness for it should weight the RSS
column more heavily than the others.

**What a full parity harness needs:** pin a release tag; run the same T3
dynamic-workflow fixture; since Lightpanda's whole value proposition is
memory footprint, this is the one incumbent where whole-stack peak RSS
(not client RSS) is the primary metric, not a secondary one — worth fixing
the RSS-measurement gap (§ Steel) before adding this lane, or the comparison
will be measuring the wrong thing for this peer specifically.

## Heritrix3

**Lane that exists (partial):** `FAILURE-LEDGER.json`'s
`heritrix-host-constraints` entry, status `BLOCKED_THEN_MEASURED_LOOPBACK`.
Earlier attempts hit an inotify watch failure and a Berkeley DB
`DiskLimitException` (needed 5 GiB, had ~199 MiB available). A later owned
loopback run did capture the expected 4 pages, but elapsed time included JVM
startup with no Webfold conversion stage measured alongside it — so there is
a real (if narrow) crawl-completion data point, but explicitly "no Heritrix
throughput result or crawler-versus-Webfold speed claim" per the ledger's own
consequence field.

**What's missing:** any timed comparison. Host resource constraints (disk,
inotify limits) blocked the original attempt; the loopback recovery proves
Heritrix *can* run in this environment but doesn't produce a number to
compare against Webfold.

**What a full parity harness needs:** provision a host with the disk/inotify
headroom Heritrix3 needs (the ledger entry gives the exact failure — 5 GiB
required, 199 MiB available — so the fix is sizing, not code); re-run the
loopback crawl with a matched Webfold WARC-mode run on the same fixture site
and record both wall times side by side, isolating JVM startup from crawl
time.

## trafilatura, selectolax

**Lanes that exist:** none. Both listed in `TECHNOLOGIES.md` as unmeasured;
both are Python content-extraction libraries with no HTTP/browser layer.

**What's missing:** everything.

**What a full parity harness needs:** these are the cheapest lanes to add in
the whole matrix — pure Python libraries, pip-installable, no browser/Docker
dependency. Reuse the Track A HTML corpus (54 fixtures) and quality-scoring
methodology verbatim; a thin Python driver calling
`trafilatura.extract()`/`selectolax`'s parser on identical bytes; latency and
RSS are trivial to capture for single-process Python libs (no subprocess
tree ambiguity, unlike Crawl4AI/Maxun/Steel). This should be the first gap
closed, not the last — it's a same-day task given the existing fixture
corpus.

## Cross-incumbent summary

| Incumbent | Lane(s) exist | Pin(s) | Quality col | RSS col | Baseline present |
|---|---|---|---|---|---|
| Firecrawl | 3, unreconciled pins | 2 different commits | partial (self-graded) | no | yes |
| Crawl4AI | 1 (T2) | 1 commit | marker-only | partial (per-process) | yes |
| Maxun | 1 partial (T3), T4 stub | 1 commit | no (status-only) | yes (T3) | yes |
| OpenSERP | 3, duplicated | 1 commit, count mismatch (17 vs 19) | n/a (exact-match) | no | partial |
| Steel | 2 (cold+warm) + quick-actions | 1 commit | no | partial (client-only) | yes |
| Scrapy | 0 | — | — | — | — |
| Crawlee | 0 | — | — | — | — |
| Colly | 0 | — | — | — | — |
| Playwright/Puppeteer | 0 (Playwright only as Crawl4AI's engine) | — | — | — | — |
| Lightpanda | 0 | — | — | — | — |
| Heritrix3 | partial (crawl-completion only) | — | n/a | no | no |
| trafilatura | 0 | — | — | — | — |
| selectolax | 0 | — | — | — | — |

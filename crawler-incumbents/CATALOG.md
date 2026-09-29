# Web-crawler / web-extraction incumbent catalogue

Evidence cut: 2026-09-29. This catalogue supports the webfold crawler research
paper. It covers the products and libraries an engineer would evaluate against
webfold in the crawl → render/JS-workflow → extract → archive space, plus the
document-conversion incumbents that appear in the same benchmark repositories
because webfold's job boundary runs crawl through convert.

## Evidence-label discipline (verbatim convention, from `webfold-bench/bench/competitive/TECHNOLOGIES.md`)

- **MEASURED** — a named operation ran and has a saved, retained result.
- **CONFORMANCE** — a bounded contract check passed; not a product-wide quality result.
- **DIRECTIONAL** — a matched observation exists, but a declared quality, whole-stack, cost, or interval gate remains open.
- **UNMEASURED** — no apples-to-apples run exists in this programme.
- **BLOCKED** — the requested operation could not run because a named prerequisite failed or was unavailable.

These labels describe *retained work in the Ptyktos benchmark repositories*,
not an inference from a README or a source module. A `MEASURED` label always
has a raw result file cited beside it.

License and language fields below come from each project's own GitHub
repository metadata (checked live via `gh api repos/<owner>/<repo>`,
2026-09-29) or, where GitHub license detection returns `NOASSERTION`, from the
project's published LICENSE text. Funding/commercial-model fields state only
what is structurally observable (does the project sell a hosted product, is
it maintained by a company, is it a nonprofit) — no funding round or revenue
figures are asserted anywhere in this file, per the no-invented-numbers rule.

---

## 1. Browser-driven extraction & workflow platforms

### Firecrawl

| | |
|---|---|
| Repo / license | [`firecrawl/firecrawl`](https://github.com/firecrawl/firecrawl), pinned at [`51bdd34f`](https://github.com/firecrawl/firecrawl/tree/51bdd34f1ae5983dde2fedb66a867e048d0886d5) · AGPL-3.0 (self-host) |
| Architecture | TypeScript service; fetch + browser-backed scrape/actions; own HTML→Markdown converter component is a separate small library (`firecrawl/html-extractor`, Rust) |
| Job boundary | Fetch, browser-backed scrape, actions, and LLM/schema extraction; crawl and site-map discovery; no archive/WARC store |
| Commercial model | Open-core: AGPL self-host + hosted managed API/cloud product |
| Webfold-bench evidence | **DIRECTIONAL COMPONENT**: pinned converter component 33.69× (2026-09-15 run) then re-measured 19.3× faster, 3.9× less memory (F.9, 2026-09-25, `webfold-bench/bench/STRUCTURED-CONVERSION.md`); full hosted API/crawl stack is **BLOCKED** (`FAILURE-LEDGER.json` → `firecrawl_full_stack`: restricted eval surface, no authorized credentials) |

### Crawl4AI

| | |
|---|---|
| Repo / license | [`unclecode/crawl4ai`](https://github.com/unclecode/crawl4ai), pinned at [`862f6bcc`](https://github.com/unclecode/crawl4ai/tree/862f6bccb9c063f49b9d42701baa0eea17a4993f) · Apache-2.0 |
| Architecture | Python, `AsyncWebCrawler` over Playwright; async HTTP+browser crawl with a memory-adaptive dispatcher |
| Job boundary | Async HTTP/browser crawl and extraction (markdown/HTML/JSON); no built-in SERP normalization; no archive store |
| Commercial model | Single-maintainer OSS repo plus a "Crawl4AI Cloud" hosted offering; no local evidence of outside VC funding |
| Webfold-bench evidence | **DIRECTIONAL** T2, local HTTP 5×50-page hermetic corpus: Webfold 250/250 markers, median 90.55 docs/s vs Crawl4AI 250/250, median 8.19 docs/s — paired median ratio **11.74×**; sampled command RSS 27,284 vs 120,124 KiB (`RESULTS.json` → `crawl4ai_t2`). Marker smoke quality, browser process-tree RSS, cost and independent gold remain open. |

### Maxun

| | |
|---|---|
| Repo / license | [`getmaxun/maxun`](https://github.com/getmaxun/maxun), pinned at [`5b946a3d`](https://github.com/getmaxun/maxun/tree/5b946a3d7c0676e53da92900c311e5ab21af4772) · AGPL-3.0 |
| Architecture | TypeScript, visual no-code workflow recorder over Chromium (`maxun-core` browser-automation package + a separate application/service layer) |
| Job boundary | Visual workflow-driven browser extraction into structured records; no archive store, no SERP normalization |
| Commercial model | Open-core: AGPL core + hosted "turn any website into a structured API" cloud product |
| Webfold-bench evidence | **DIRECTIONAL_CORE_ONLY**: `maxun-core` 5/5 exact local click→extract workflows, median 6.08 s, p95 6.49 s, sampled RSS 214,120 KiB. Webfold's Maxun-shaped workflow contract on the identical fixture: 5/5 `Page 2` status hits, median 7.92 ms, p95 15.92 ms — labelled **MEASURED_CONFORMANCE_ONLY**, status-field-only, no `.record` ID check succeeded (`FAILURE-LEDGER.json` → `maxun-fixture-status-only`). Full Maxun application stack, complete record-extraction semantics, and whole-stack memory/cost are UNMEASURED. |

### Steel (steel-browser)

| | |
|---|---|
| Repo / license | [`steel-dev/steel-browser`](https://github.com/steel-dev/steel-browser), pinned at [`2b41124d`](https://github.com/steel-dev/steel-browser/tree/2b41124d8e2953b0afe355c534e3c9aa71edae26) · Apache-2.0 |
| Architecture | TypeScript/Node service; persistent browser sessions over Puppeteer/CDP; Docker + native (DuckDB) build dependencies |
| Job boundary | Session-oriented browser automation; `/v1/scrape`, `/v1/screenshot`, `/v1/pdf` quick actions; no archive store |
| Commercial model | Open-core: Apache-2.0 self-host + steel.dev hosted browser-infrastructure product |
| Webfold-bench evidence | **DIRECTIONAL** T3/T8: cold 5/5 exact workflows, median 1,542.52 ms (p95 1,931.75 ms); warm 5/5, median 204.65 ms (max 359.30 ms); scrape/screenshot/PDF quick actions returned HTTP 200 (`RESULTS.json` → `steel_t3_t8`). Server startup, whole-stack process-tree memory, cost, and independent rendering quality are open. |

### Lightpanda (lightpanda-io/browser)

| | |
|---|---|
| Repo / license | [`lightpanda-io/browser`](https://github.com/lightpanda-io/browser) · AGPL-3.0 |
| Architecture | Zig; purpose-built headless browser (not a Chromium wrapper) exposing CDP/WebDriver automation; rendering scope is narrower than a full browser engine by design |
| Job boundary | Headless browser automation over CDP/WebDriver for AI/automation workloads; DOM/HTML output; no archive store, no SERP normalization |
| Commercial model | Open-core: AGPL-3.0 engine + lightpanda.io hosted headless-browser cloud |
| Webfold-bench evidence | **UNMEASURED — source capability only.** `TECHNOLOGIES.md` records it as "applicable T3/T8 browser peer; source capability only, not run." No fixture, timing, or rendering-parity run exists in this programme. |

### Playwright / Puppeteer

| | |
|---|---|
| Repo / license | [`microsoft/playwright`](https://github.com/microsoft/playwright) · Apache-2.0 (Microsoft) — [`puppeteer/puppeteer`](https://github.com/puppeteer/puppeteer) · Apache-2.0 (Chrome team origin) |
| Architecture | TypeScript automation libraries over Chromium/Firefox/WebKit (Playwright) or Chrome/Firefox (Puppeteer) via CDP; no server component of their own |
| Job boundary | Browser navigation, actions, isolation, screenshots, PDF, page evaluation — building blocks other crawlers (Crawlee, Crawl4AI, custom code) embed, not a crawl product by themselves |
| Commercial model | Vendor-backed free OSS (Microsoft / Google); no hosted product of their own (third parties like Steel and Browserless sell hosted execution around them) |
| Webfold-bench evidence | **UNMEASURED — comparators, not run as peer arms.** `TECHNOLOGIES.md`: "Browser control comparators for T3/T8, not parser results; not run as peer arms." |

---

## 2. Non-browser HTTP crawl frameworks

### Scrapy

| | |
|---|---|
| Repo / license | [`scrapy/scrapy`](https://github.com/scrapy/scrapy) · BSD-3-Clause |
| Architecture | Python, asynchronous (Twisted-based) crawl engine; CSS/XPath selectors; item pipelines |
| Job boundary | Raw HTTP crawl, selector-based extraction, items/feeds, scheduling, retries; browser JS only via third-party integrations (scrapy-playwright etc.) |
| Commercial model | Maintained by Zyte (commercial scraping-infrastructure company); BSD OSS core |
| Webfold-bench evidence | **UNMEASURED.** `TECHNOLOGIES.md`: "Applicable T1/T2/T4/T7 peer; not run in this programme." `VALIDATION-BACKLOG.md` fair-peer-extensions row: needs matched CSS/XPath extraction against independent gold, redirects/errors/dedupe, cold/warm crawl and resource rows. |

### Crawlee

| | |
|---|---|
| Repo / license | [`apify/crawlee`](https://github.com/apify/crawlee) · Apache-2.0 |
| Architecture | TypeScript/JavaScript; unified HTTP (Cheerio/JSDOM) and browser (Playwright/Puppeteer) crawler classes with shared request-queue, retry, and proxy-rotation infrastructure |
| Job boundary | HTTP/browser crawling, queues, extraction, retries; selectors and LLM-integration extraction; no archive store |
| Commercial model | Maintained by Apify (commercial scraping/actor-marketplace platform); Apache-2.0 OSS core |
| Webfold-bench evidence | **UNMEASURED.** `TECHNOLOGIES.md`: "Applicable T2/T3/T4/T7 peer; not run in this programme." Needed next comparison: Cheerio/Playwright strata, queue/retry behaviour, exact final-state and record checks. |

### Colly

| | |
|---|---|
| Repo / license | [`gocolly/colly`](https://github.com/gocolly/colly) · Apache-2.0 |
| Architecture | Go; synchronous/concurrent HTTP scraping and crawling library with a goquery-based selector API and built-in caching |
| Job boundary | Go HTTP scraping/crawling, selectors, concurrency, caching; JS execution requires an external browser adapter |
| Commercial model | Community-maintained OSS; no hosted commercial product evidenced locally |
| Webfold-bench evidence | **UNMEASURED.** `TECHNOLOGIES.md`: "Applicable raw HTTP/T2/T7 peer; not run in this programme." JS track explicitly requires naming a browser adapter before a fair T3 run. |

---

## 3. SERP / search-result parsing

### OpenSERP

| | |
|---|---|
| Repo / license | [`karust/openserp`](https://github.com/karust/openserp), pinned at [`29c7b0fb`](https://github.com/karust/openserp/tree/29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9) · MIT |
| Architecture | Go; self-hosted SERP API; per-engine parser packages (baidu, bing, duckduckgo, ecosia, google, yandex) plus a browser-rendering layer for live query issuance |
| Job boundary | Saved/live SERP → normalized result rows (rank, URL, title, snippet, ad, classification); this catalogue only measures the parser layer, not its browser/live-query path |
| Commercial model | Single-maintainer OSS project; no commercial entity evidenced locally |
| Webfold-bench evidence | **MEASURED field parity + MEASURED in-process performance.** 19/19 exact normalized cases across all six engines, matching all six upstream Go parser-unit packages (`RESULTS.md` T5; `openserp/REPORT.md`). Performance (closed 2026-09-25, F.8): webfold median 1.58 ms vs OpenSERP median 7.47 ms per fixture (in-process, warm runtime) — **4.7× faster** median, 4.3× geometric mean, up to 5.0× on the largest fixture; aggregate throughput 5.45 MiB/s vs 1.19 MiB/s. Public regression fixtures, not unseen holdout; live relevance/freshness and adversarial-captcha-classifier robustness remain UNMEASURED. |

### NEEDLE (Keenable AI) — reference benchmark, not a webfold peer

| | |
|---|---|
| Source | [Keenable AI NEEDLE announcement](https://www.marktechpost.com/2026/08/31/keenable-ai-open-sources-needle-a-live-search-benchmark-that-rebuilds-its-query-set-every-hour/amp/); reference implementation under `webfold-bench/bench/competitive/needle/` |
| Architecture | Python CLI; regenerates its query set hourly/daily from live public sources (RSS, Google Trends, SEC XBRL, arXiv, Europe PMC, CourtListener) across five verticals (News, Finance, Scholar, Deep-tail, Legal) |
| Job boundary | Scores 15 *search APIs* (Exa, Keenable, Perplexity, Google, etc.) against a pooled-oracle `ultimate` ceiling — not a crawler or extraction library itself |
| Commercial model | Keenable AI product; NEEDLE itself is open-sourced as a benchmark |
| Webfold-bench evidence | **UNMEASURED — reference only.** Webfold is not one of the 15 scored search APIs. `needle/README.md` frames the only fair comparison as a downstream delta: pipe a NEEDLE engine's top-5 URLs through `webfold scrape` and compare nDCG@5 of the engine's own snippets vs Webfold's cleaned markdown. No such run has been executed; `REPORT.md` is a placeholder. |

---

## 4. Archival crawling & replay

### Heritrix 3

| | |
|---|---|
| Repo / license | [`internetarchive/heritrix3`](https://github.com/internetarchive/heritrix3) · Apache-2.0 (project LICENSE text; GitHub license-detection API returns `NOASSERTION` for this repo) |
| Architecture | Java; web-scale archival crawler with checkpoint/recovery, politeness/scope rules, and native WARC writing |
| Job boundary | Archival crawl, WARC writing, checkpoint/recovery, crawl-scope limits; no page-workflow (JS/click) contract, no structured extraction beyond WARC records |
| Commercial model | Internet Archive (nonprofit) project; free OSS |
| Webfold-bench evidence | **BLOCKED_THEN_MEASURED_LOOPBACK.** Earlier attempts hit inotify and Berkeley DB disk-space failures requiring 5 GiB with ~199 MiB available. The latest owned loopback capture completed the expected four pages (4/4), but elapsed time includes JVM startup and there is no Webfold-conversion stage or crawler-throughput comparison (`FAILURE-LEDGER.json` → `heritrix-host-constraints`). |

### Common Crawl

| | |
|---|---|
| Source | [Common Crawl getting-started](https://commoncrawl.org/get-started) |
| Architecture | Public WARC/WAT/WET dataset produced by a large-scale (Nutch-derived) crawl pipeline; consumers access it via HTTP range requests against S3/CDX index, not by running the crawler themselves |
| Job boundary | Public WARC dataset retrieval; no live crawl workflow of your own; no SERP; raw archived bytes out |
| Commercial model | Common Crawl Foundation, 501(c)(3) nonprofit; data hosted as an AWS Open Data Sponsorship dataset |
| Webfold-bench evidence | **MEASURED, bounded.** Three complete responses retrieved from a bounded Common Crawl prefix and converted (HTML/Markdown) via Webfold's WARC lane (`RECORDING-STATUS.md` → w5). Three records establish wiring, not archive-scale quality or throughput (`VALIDATION-BACKLOG.md`). |

### Wayback Machine

| | |
|---|---|
| Source | [Wayback Availability API docs](https://archive.org/help/wayback_api.php) |
| Architecture | Hosted historical-snapshot index + replay service operated by the Internet Archive; underlying replay stacks (OpenWayback/pywb) are separately open source, but the public service itself is not something you self-host for this comparison |
| Job boundary | Historical availability lookup and replay of archived bytes; no capture workflow of your own |
| Commercial model | Internet Archive (nonprofit) service |
| Webfold-bench evidence | **BLOCKED.** The availability endpoint returned HTTP 429 (117-byte body, no `Retry-After`), reproduced independently via Python and curl; zero automatic retries were issued (`FAILURE-LEDGER.json` → `wayback-http-429`). Replay/live comparison is UNVERIFIED; the 429 must not be attributed to a Webfold fetch failure. |

---

## 5. Content-extraction / parsing components

### trafilatura

| | |
|---|---|
| Repo / license | [`adbar/trafilatura`](https://github.com/adbar/trafilatura) · Apache-2.0 |
| Architecture | Python; main-text and metadata extraction library (readability-style boilerplate removal), no crawl or browser layer of its own |
| Job boundary | Main-text, metadata, and comment extraction from already-fetched HTML; text/Markdown out; no fetch, no crawl, no render |
| Commercial model | Originated as an academic tool (Berlin-Brandenburg Academy of Sciences); single primary maintainer; no commercial entity evidenced locally |
| Webfold-bench evidence | **UNMEASURED.** `TECHNOLOGIES.md`: "Applicable T1 content component peer; not run in this programme." Fair-extension requirement: independent article/document gold with precision/recall, structure, and metadata checks. |

### selectolax

| | |
|---|---|
| Repo / license | [`rushter/selectolax`](https://github.com/rushter/selectolax) · MIT |
| Architecture | Cython bindings over the Modest and Lexbor C HTML engines; CSS-selector HTML tree access, no crawl or extraction semantics of its own |
| Job boundary | HTML parsing and CSS-selection component only; text/HTML nodes out |
| Commercial model | Single-maintainer OSS; no commercial entity evidenced locally |
| Webfold-bench evidence | **UNMEASURED.** `TECHNOLOGIES.md`: "Applicable T1/T4 parser component peer; not run in this programme." Fair-extension requirement: same saved-HTML selectors and structured-field gold, parser-only timing. |

---

## 6. Render / print output

### WeasyPrint

| | |
|---|---|
| Repo / license | [`Kozea/WeasyPrint`](https://github.com/Kozea/WeasyPrint) · BSD-3-Clause |
| Architecture | Python; standalone HTML/CSS-to-PDF layout and rendering engine (not a browser, no JS execution) |
| Job boundary | HTML/CSS → PDF print rendering only |
| Commercial model | Maintained by Kozea (software consultancy); sponsorship/OpenCollective-funded OSS |
| Webfold-bench evidence | **BLOCKED.** P1 (Bedrock `htmlfold` vs WeasyPrint) never produced a matched result: the Bedrock `htmlfold` binary was absent after an `ENOSPC` build failure (`FAILURE-LEDGER.json` → `bedrock-htmlfold-enospc`). No PDF timing, layout, page-count, or visual-quality comparison exists. WeasyPrint's capability is source-documented only in this programme. |

---

## 7. Adjacent document-conversion incumbents (cited in the same evidence programme)

Webfold's job boundary continues past crawl/extraction into document conversion,
and the same bench repositories (`webfold-bench/bench/STRUCTURED-CONVERSION.md`,
`superdocuments-bench`, `webfold-bench/bench/ocr-vs-incumbents`) run these as
incumbents. They are not web crawlers; they are included because a reader of
the crawler paper will find them cited by name in the linked bench evidence.

| Tool | Repo / license | What it does | Webfold-bench evidence |
|---|---|---|---|
| Pandoc | [`jgm/pandoc`](https://github.com/jgm/pandoc) · GPL-2.0-or-later, Haskell | Universal document-format converter; **cannot read PDF or XLSX by default** | **MEASURED** (F.7, structured-conversion): 37 ms/call subprocess median vs webfold_cli 5.8 ms — webfold_cli **6.6× faster** subprocess-to-subprocess; 329 docs/s vs webfold in-process 128,531 docs/s at 16 workers. Also run against superdocuments OCR fixtures (`ocr-vs-incumbents`), where it records as `error_count` since Pandoc's PDF reader is not built into 3.x. |
| MarkItDown | [`microsoft/markitdown`](https://github.com/microsoft/markitdown) · MIT, Python | Microsoft's file/Office-to-Markdown tool, LLM-input oriented | **MEASURED** (F.7): 49,800 ms/call subprocess median (Python-startup-dominated) vs webfold_cli 5.8 ms — webfold_cli **724× faster** subprocess-to-subprocess; 3 docs/s vs webfold in-process 128,531 docs/s at 16 workers. Caveat recorded: a long-running MarkItDown service (its own MCP server) would be materially faster than the measured cold-subprocess shape. |
| `firecrawl/anydoc` | [`firecrawl/anydoc`](https://github.com/firecrawl/anydoc) · MIT, Rust | Office/CSV/EPUB/PDF → Markdown converter, same upstream calamine as webfold's XLS path | **MEASURED** across Track B (45/45 public fixtures, hot 27.7 µs vs 155.5 µs, ~5.6× on this corpus), Track E throughput (up to 1,112× at 64 workers high-repeat, byhash config), and Track E RSS (~78 MiB vs webfold's ~18 MiB at 64 workers). Conversion success is explicitly not a fidelity score; DOCX/PPTX math (LaTeX) reconstruction is a recorded Webfold gap. |
| `firecrawl/html-extractor` | [`firecrawl/html-extractor`](https://github.com/firecrawl/html-extractor) · Apache-2.0, Rust | HTML main-content extractor, page-type aware | **MEASURED** Track A: 54/54 fixtures converted by both; Firecrawl 1.000 mean quality vs Webfold 0.955 mean on 52 asserted fixtures (Webfold has 10 forbidden-string leaks — a real quality deficit); hot median 70.5 µs vs Webfold 14.0 µs (~5.0×). |
| calamine (+ Apeiron fork) | [`tafia/calamine`](https://github.com/tafia/calamine) · MIT, Rust | Pure-Rust XLS/XLSX/XLSB/ODS reader; upstream dependency of both webfold and `firecrawl/anydoc` | **MEASURED** Track C: Apeiron-backed fork (storage-layer swap only, parser bytes identical — diff verified) vs upstream, 12/12 and 17/17 matching outputs, hot/cold deltas within noise (~±10%); not a general performance win, a storage-swap confirmation. |

---

## Primary source index

All GitHub links above were confirmed live via `gh api repos/<owner>/<repo>`
on 2026-09-29 for license and primary language. Pinned revisions for the five
products with a frozen benchmark checkout (Firecrawl, Crawl4AI, Maxun,
OpenSERP, Steel) are recorded in
[`webfold-bench/bench/competitive/upstreams.json`](/home/ctown/projects/webfold-bench/bench/competitive/upstreams.json).
The complete primary-source table (one row per peer, applicable job boundary)
is in
[`webfold-bench/bench/competitive/TECHNOLOGIES.md`](/home/ctown/projects/webfold-bench/bench/competitive/TECHNOLOGIES.md).

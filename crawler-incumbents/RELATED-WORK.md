# Related work (section skeleton)

Draft for the webfold crawler research paper. Author line follows
`ptyktos/PUBLICATIONS.md` convention: Clay Townsend, Liam Lloyd, Lucas
Rose-Winters. Style follows `ptyktos/drafts/PAPER_STYLE.md`: standard terms
first, no internal proof/product names in the opening paragraphs, every
comparative claim attributed to a named benchmark with units, and every
category (Measured / Formal / Implemented / Hypothesis / Design) kept
separate rather than blended into one sentence. Numbers below are quoted only
where a measured run exists; every other sentence describes capability from
the project's own primary source, not a benchmark result. See
[`CATALOG.md`](CATALOG.md) for the full evidence table and
[`GAPS.md`](GAPS.md) for what remains unmeasured.

---

## 1. Browser-driven extraction and workflow automation

A first line of prior work treats web extraction as a browser-automation
problem: drive a real or purpose-built browser engine, then read the DOM or
run an in-page script to pull structured content. Playwright [1] and
Puppeteer [2] are the foundational libraries in this category — neither
ships a crawl product of its own; they expose navigation, action, and
evaluation primitives that higher-level tools build on. Firecrawl [3] and
Crawl4AI [4] both wrap this layer with fetch/browser dispatch, retry and
extraction logic aimed at LLM-ready Markdown/JSON output; Firecrawl adds an
AGPL self-host tier beside a hosted API, while Crawl4AI ships as an
Apache-2.0 async Python crawler with an optional hosted cloud tier. Maxun [5]
takes a different interface approach — a visual, no-code workflow recorder
over Chromium rather than a scripting API — while Steel [6] focuses on
session infrastructure (persistent CDP sessions, scrape/screenshot/PDF quick
actions) rather than extraction semantics. Lightpanda [7] departs from the
Chromium-wrapper pattern entirely: a purpose-built headless browser engine
written in Zig, exposing CDP/WebDriver automation with a narrower rendering
surface than a full browser by design.

Where a matched run exists, the paper reports it directly: webfold's
converter component measured 19.3× faster than Firecrawl's pinned converter
on identical saved bytes (3.9× less peak memory; `CATALOG.md` §1), and a
five-block local-HTTP corpus run measured an 11.74× paired-median throughput
ratio against Crawl4AI 0.9.3. Both are labelled DIRECTIONAL in the source
evidence: neither is a whole-stack, independent-quality-gated result. Maxun,
Steel, and Playwright/Puppeteer/Lightpanda entries in this section describe
capability from primary sources only, pending the T3/T8 runs listed in
`GAPS.md` §2.

## 2. Non-browser HTTP crawl frameworks

A second line treats crawling as a scheduling and selector-extraction
problem over raw HTTP, without a browser in the loop unless one is bolted on.
Scrapy [8] is the longest-established example — a Twisted-based async Python
engine with CSS/XPath selectors, item pipelines, and third-party
browser-integration middleware for JS-heavy pages. Crawlee [9] generalizes
the same shape to Node.js/TypeScript, unifying Cheerio/JSDOM HTTP crawling
and Playwright/Puppeteer browser crawling behind one request-queue and
retry/proxy-rotation abstraction. Colly [10] is the Go analogue: a
goquery-based selector API with built-in response caching, synchronous by
default with opt-in concurrency. All three are named "applicable" peers to
webfold's T1/T2/T4/T7 job boundary in the existing evidence programme, and
none has a matched run yet (`GAPS.md` §2) — this section is written to
Implemented/Design-category claims about their architecture, not Measured
claims about their throughput relative to webfold.

## 3. SERP normalization and live search

A separate job boundary — parsing search-engine result pages into normalized
rows rather than crawling arbitrary sites — is covered by OpenSERP [11], a
Go self-hosted SERP API with dedicated parser packages per engine (Baidu,
Bing, DuckDuckGo, Ecosia, Google, Yandex). This is the one peer in the
catalogue with both a field-parity and a performance number: webfold matched
OpenSERP's parser oracle on 19/19 saved fixtures across all six engines, and
an in-process latency comparison on the same fixtures measured webfold at a
4.7× faster median parse time (4.3× geometric mean; up to 5.0× on the largest
fixture). Both figures are fixture-bound — the corpus is public upstream
regression data, not an unseen holdout, and live relevance/freshness remains
unmeasured.

NEEDLE [12], a live benchmark that regenerates its query set hourly from
public sources across five verticals (News, Finance, Scholar, Deep-tail,
Legal), sits adjacent to this section as a reference oracle rather than a
peer: it scores upstream search APIs against a pooled-oracle ceiling, not
extraction libraries. The paper positions webfold's relevance to NEEDLE as an
unrun downstream experiment — replacing a scored engine's raw snippets with
webfold-cleaned markdown and measuring the nDCG@5 delta — rather than a
completed comparison (`GAPS.md` §8).

## 4. Archival crawling and replay

A third tradition treats crawling as a preservation problem: capture bytes
once, at scale, into a durable and replayable format. Heritrix 3 [13], the
Internet Archive's archival-quality crawler, and the Wayback Machine's
availability/replay API [14] represent the operational and access sides of
that tradition; Common Crawl [15] represents its output as a standing public
dataset (WARC/WAT/WET) rather than a crawler you run yourself. None of the
three shares webfold's T1–T8 job boundary directly — archival crawl,
checkpoint/recovery, and replay are a separate lane (`PLAN.md` line 40) — and
none has a throughput or quality number in the current evidence programme:
Heritrix has one loopback capture whose timing includes JVM startup, Wayback
returned an HTTP 429 before any request reached Webfold, and Common Crawl has
only a three-response wiring check against one bounded prefix.

## 5. Content-extraction and parsing components

Below the crawler layer sit single-purpose extraction components consumed by
higher-level tools rather than run standalone: trafilatura [16] (Python
main-text and metadata extraction, boilerplate removal) and selectolax [17]
(Cython bindings over the Modest/Lexbor HTML engines for CSS-selector tree
access). Both are named T1/T4 component peers with no matched run yet.

## 6. Document conversion (adjacent job boundary)

Webfold's job boundary continues past extraction into document conversion,
where the applicable incumbents shift to Pandoc [18] (the Haskell universal
document converter, no native PDF or XLSX input), Microsoft's MarkItDown [19]
(Python, LLM-input-oriented Markdown conversion), and two smaller Rust
libraries from the Firecrawl organization — `anydoc` [20] (Office/CSV/EPUB/PDF
to Markdown, sharing webfold's upstream calamine dependency) and
`html-extractor` [21] (page-type-aware HTML main-content extraction). This is
the one area of the catalogue with dense, multi-angle measurement: an
in-process subprocess-vs-library comparison at 16 concurrent workers measured
webfold's in-process path at 128,531 docs/s against Pandoc's 329 docs/s and
MarkItDown's 3 docs/s, and a public-fixture Track A run found Firecrawl's
html-extractor at a higher mean quality score (1.000 vs 0.955) with a real
recorded webfold gap (10 forbidden-string leaks) alongside a 5.0× hot-path
speed advantage for webfold. Both directions — the speed number and the
quality deficit — are reported together per `PAPER_STYLE.md`'s claim
discipline: neither stands without the other.

## Positioning statement (draft)

Webfold's contribution, relative to this landscape, is not a new point in any
one of sections 1–6 but a single crawl→render→extract→convert→archive
pipeline that currently has partial, honestly-labelled evidence against at
least one incumbent in five of the six categories above (§1 Firecrawl/
Crawl4AI, §3 OpenSERP, §4 Common Crawl/Heritrix wiring, §6 Pandoc/MarkItDown/
anydoc/html-extractor) and zero measured evidence in one (§2, non-browser
crawl frameworks) and one component category (§5). The paper's results
section reports only the MEASURED/DIRECTIONAL/CONFORMANCE rows in
`CATALOG.md`; this related-work section exists to place webfold in the
landscape, not to repeat those numbers.

---

## References

1. Playwright. https://playwright.dev/docs/intro — https://github.com/microsoft/playwright
2. Puppeteer. https://pptr.dev/guides/getting-started — https://github.com/puppeteer/puppeteer
3. Firecrawl. https://docs.firecrawl.dev/features/scrape — https://github.com/firecrawl/firecrawl (pinned `51bdd34f`)
4. Crawl4AI. https://docs.crawl4ai.com/ — https://github.com/unclecode/crawl4ai (pinned `862f6bcc`)
5. Maxun. https://github.com/getmaxun/maxun (pinned `5b946a3d`)
6. Steel. https://github.com/steel-dev/steel-browser (pinned `2b41124d`)
7. Lightpanda. https://lightpanda.io/docs/ — https://github.com/lightpanda-io/browser
8. Scrapy. https://docs.scrapy.org/en/latest/intro/overview.html ; selectors: https://docs.scrapy.org/en/latest/topics/selectors.html
9. Crawlee. https://crawlee.dev/ — Playwright crawler example: https://crawlee.dev/js/docs/examples/playwright-crawler
10. Colly. https://github.com/gocolly/colly
11. OpenSERP. https://github.com/karust/openserp (pinned `29c7b0fb`)
12. NEEDLE (Keenable AI). https://www.marktechpost.com/2026/08/31/keenable-ai-open-sources-needle-a-live-search-benchmark-that-rebuilds-its-query-set-every-hour/amp/
13. Heritrix 3. https://heritrix.readthedocs.io/en/latest/ — https://github.com/internetarchive/heritrix3
14. Wayback Machine Availability API. https://archive.org/help/wayback_api.php
15. Common Crawl. https://commoncrawl.org/get-started
16. trafilatura. https://trafilatura.readthedocs.io/en/latest/ — https://github.com/adbar/trafilatura
17. selectolax. https://github.com/rushter/selectolax
18. Pandoc. https://github.com/jgm/pandoc
19. MarkItDown. https://github.com/microsoft/markitdown
20. firecrawl/anydoc. https://github.com/firecrawl/anydoc (pinned `261fc25`)
21. firecrawl/html-extractor. https://github.com/firecrawl/html-extractor (pinned `0a2b743`)
22. WeasyPrint. https://doc.courtbouillon.org/weasyprint/stable/api_reference.html — https://github.com/Kozea/WeasyPrint

All pinned revisions are cross-checked against
[`webfold-bench/bench/competitive/upstreams.json`](/home/ctown/projects/webfold-bench/bench/competitive/upstreams.json).

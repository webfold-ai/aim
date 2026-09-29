# Evidence gaps, mapped to tracks

Evidence cut: 2026-09-29. Track definitions (T1–T8) are from
[`webfold-bench/bench/competitive/PLAN.md`](/home/ctown/projects/webfold-bench/bench/competitive/PLAN.md):

| Track | Job |
|---|---|
| T1 | Saved HTML → main-content Markdown |
| T2 | Local HTTP corpus → usable documents |
| T3 | Dynamic page/workflow → required final content |
| T4 | HTML → structured records |
| T5 | Saved SERP → normalized search results |
| T6 | Live query → search results |
| T7 | Crawl/site-map and repeated retrieval |
| T8 | Product coverage and operation |

Heritrix, Wayback, Common Crawl and WeasyPrint sit outside T1–T8 as a
separate archival/rendering lane (`PLAN.md` line 40).

## Coverage matrix

`M` = a matched run exists (see label); `—` = applicable but not run; blank = not applicable to that peer.

| Peer | T1 | T2 | T3 | T4 | T5 | T6 | T7 | T8 |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Firecrawl | M (component, DIRECTIONAL_COMPONENT) | — | — (browser/actions) | — | | | — | — |
| Crawl4AI | — (no raw-HTML entry point) | M (DIRECTIONAL, 11.74×) | — | — | | | — | — |
| Maxun | — | — | M (core+webfold contract, status-only) | — | | | — | — |
| Steel | | | M (DIRECTIONAL, cold+warm) | | | | | M (quick actions HTTP 200) |
| OpenSERP | | | | | **M (19/19 field parity + 4.7× perf)** | — | | |
| Lightpanda | | | — (source only) | | | | | — |
| Playwright/Puppeteer | | | — (comparators, not run as peer arms) | | | | | — |
| Scrapy | — | — | | — | | | — | |
| Crawlee | | — | — | — | | | — | |
| Colly | — | — | | | | | — | |
| trafilatura | — | | | | | | | |
| selectolax | — | | | — | | | | |
| Heritrix | (archival lane) BLOCKED_THEN_MEASURED_LOOPBACK — no throughput result | | | | | | | |
| Wayback | (archival lane) BLOCKED — HTTP 429, no replay | | | | | | | |
| Common Crawl | (archival lane) M, bounded (3 responses) | | | | | | | |
| WeasyPrint | (render lane) BLOCKED — ENOSPC, no result | | | | | | | |

Robustness/load (R1–R11 in `VALIDATION-BACKLOG.md`) sits outside this matrix
entirely: every row is UNMEASURED against every peer, webfold included.

## Priority order — what blocks the paper most

### 1. Unresolved test-suite integrity issue (blocks *any* parity claim)

The full webfold test suite hung at `scrape_options::tests::test_plain_text_basic`
and was Ctrl-C'd rather than completing (`FAILURE-LEDGER.json` →
`full-suite-plain-text-hang`, status `FAILURE_RECORDED`). No raw stdout/stderr
artifact is retained. Separately, the Maxun dynamic-workflow fixture only
checked a single status field (`Page 2`); the `.record` ID assertion failed
or was absent, and the earlier generic headless run returned `Page 1`, not
`Page 2` (`FAILURE-LEDGER.json` → `maxun-fixture-status-only`). Until the
hang is reproduced with a retained command/exit-code and the dynamic fixture
gets a real ID check, the paper cannot describe *any* T3 dynamic-workflow
result as general parity — only as the narrow status-field conformance it is.
This is priority 1 because it is a correctness gate on the evidence already
collected, not new evidence to gather.

### 2. Eight named peers have zero measured runs

Scrapy, Crawlee, Colly, trafilatura, selectolax, Playwright, Puppeteer, and
Lightpanda are all named as "applicable" in `TECHNOLOGIES.md` and all carry
"not run in this programme." That is 8 of the 17 primary-catalogue peers —
the paper's landscape section can name them and cite their primary docs, but
cannot show a single first-party number for the majority of the products
readers will expect to see benchmarked. `VALIDATION-BACKLOG.md`'s "Fair peer
extensions" table already specifies the exact next comparison for each:

| Peer | Required next comparison |
|---|---|
| Scrapy | CSS/XPath extraction against independent gold, redirects/errors/dedupe, cold/warm crawl, resource rows |
| Crawlee | Cheerio/Playwright strata, queue/retry behavior, exact final-state and record checks |
| Colly | Same raw local corpus and selector contract; JS track needs an explicitly named browser adapter |
| trafilatura | Independent article/document gold with precision/recall, structure and metadata checks |
| selectolax | Same saved HTML selectors and structured field gold; parser-only timing |
| Playwright | Same local dynamic fixture, cold/persistent sessions, readiness, final DOM/IDs, process-tree RSS |
| Puppeteer | Same browser fixture and output checks; startup and persistent-session strata |
| Lightpanda | Same workflow/DOM contract, browser/version disclosure, rendering limitations, full-stack memory |

### 3. Robustness/load is entirely unmeasured (R1–R11)

No malformed-input, timeout, retry-storm, isolation, cancellation,
restart/recovery, soak, resource-limit, OOM, or protocol-stress row has a
retained result — for webfold or any peer. A vendored k6 v1.7.1 binary exists
with no script or run output (`FAILURE-LEDGER.json` → `k6-load-not-run`).
Any production-readiness claim in the paper (not just a speed claim) is
unsupported until at least R1–R3 and R7 (malformed input, timeouts,
retry-storm, soak) exist for webfold with a peer alongside it.

### 4. Archival lane is incomplete on all three fronts

- **Heritrix**: only a loopback capture (4/4 expected pages) exists, and its
  elapsed time includes JVM startup with no Webfold-conversion stage — there
  is no crawler-throughput number at all (`heritrix-host-constraints`).
- **Wayback**: the availability endpoint returned HTTP 429 with no
  `Retry-After` before Webfold was invoked; replay is entirely UNVERIFIED
  (`wayback-http-429`).
- **Common Crawl**: only three responses from one bounded prefix were
  converted; this proves WARC-range wiring, not archive-scale quality or
  throughput.

This lane is named explicitly in the task brief (Heritrix, Wayback, Common
Crawl are all required catalogue entries), so a paper claiming to cover
"archive/replay" as a job boundary has no throughput or quality number to
report for any of the three — only wiring checks.

### 5. WeasyPrint / render lane is fully blocked

P1 (Bedrock `htmlfold` vs WeasyPrint) never ran: the `htmlfold` binary was
absent after an `ENOSPC` build failure (`bedrock-htmlfold-enospc`). No PDF
timing, layout, page-count, or visual-quality comparison exists. This blocks
one full row of the requested catalogue (render output) rather than degrading
an existing one.

### 6. Firecrawl's full stack is blocked on access, not effort

The public scrape-evals workflow requires restricted repository access and
credentials Ptyktos does not hold (`firecrawl_full_stack`, `BLOCKED`). Only
the converter component (T1) has a number. Firecrawl is the most
commercially visible incumbent in this space; the paper can report the
component ratio honestly but cannot make any T2/T3/T4/T7/T8 claim about the
hosted product without either a self-hosted pinned stack or an authorized
eval surface — neither of which currently exists.

### 7. T4 (structured extraction) and T6 (live query) have no rows at all

Every peer applicable to T4 (Maxun, Crawl4AI, Firecrawl) and T6 (OpenSERP
live, other configured peers) shows "not run" or only an informal outcome
classification (the w4 demo: Google/Bing fetched-unvalidated, DuckDuckGo
challenge-blocked, SearXNG unconfigured — explicitly not a T6 run). These are
two of the eight tracks with zero MEASURED or DIRECTIONAL rows anywhere in
the programme.

### 8. NEEDLE downstream-delta comparison was never run

Lowest priority: NEEDLE is a reference oracle, not a peer, and its own
`REPORT.md` is a placeholder. Running the prescribed "pipe a NEEDLE engine's
top-5 through `webfold scrape`, compare nDCG@5" experiment would give the
paper an external, third-party-oracle-anchored quality number, but nothing
in the current programme depends on it existing.

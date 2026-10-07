# B1: Exa open-benchmark intake and verification

Generated 2026-10-07 from the live checkout of
`github.com/exa-labs/benchmarks` (MIT) using its own `data/loaders.py`.

## 1. Row counts vs README

| Dataset | README claim | Loader count | Per-track breakdown | Match? |
|---------|-------------:|-------------:|---------------------|--------|
| People Search | 1,400 | **1,400** | n/a | OK |
| Company Search | 839 | **839** | retrieval 605, rag 234 | totals match; Operately inventory B4xM… reports "605 retrieval + 201 RAG" from an older blog reading — actual RAG count is 234 (171 static + 63 dynamic splits) |
| Publication Retrieval | 1,866 | **1,866** | paper 1,472, tot 394 | OK (README text says "known-item + ToT"; we report them as `paper` + `tot` per the `track` field) |
| WebCode (total) | 840 | **840** | highlights 250, rag 307, contents 250, e2e 33 | OK (RAG README text says 307, blog says 317 — data is 307) |
| WebCode (runnable) | 557 | **557** | highlights 250 + rag 307 | OK |

`results/b1_exa_dataset_counts.json` carries the raw numbers plus a
`sha256:` revision per bundled dataset, so any future pull can be checked
against the same bytes.

## 2. Bundled-vs-blog discrepancies to flag

1. **Company RAG count**: the Operately inventory B4xM… quotes "605
   retrieval + 201 RAG" from an older blog reading; the bundled
   `data/company.jsonl` actually has **234 rows with `track == "rag"`**
   (171 static + 63 dynamic splits). The total 839 is correct.
2. **WebCode RAG count**: blog says 317 RAG, README says 307, data has
   **307**. Use 307.

## 3. Public QA sets — download locations, sizes, licences

`results/b1_fetch_public_qa.json` and `results/b1_fetch_v2.json`
record the URL, the bytes, and the SHA-256 we actually received.

| Suite | Pinned source | Bytes | Rows | Licence | Runnable now? |
|---|---|---:|---:|---|---|
| FRAMES | HF `google/frames-benchmark` @ `58d9fb6` `test.tsv` | 484,887 | 824 (per dataset card "824 challenging multi-hop questions") | Apache-2.0 | yes |
| DSQA | HF `google/deepsearchqa` @ `b2623f8` `DSQA-full.csv` | 355,106 | 900 | Apache-2.0 (per HF card) | yes (needs model for grading) |
| WideSearch | HF `ByteDance-Seed/WideSearch` @ `6531a7e` `widesearch.jsonl` | 445,269 | 200 | MIT | yes (CSV gold) |
| BrowseComp | openaipublic `browse_comp_test_set.csv` | 1,196,283 | 1,266 | per OpenAI terms; **XOR-encrypted** with row canary | only after decryption (loader handles it); agentic only |
| SimpleQA | openaipublic `simple_qa_test_set.csv` | 2,012,910 | 4,326 | MIT (per HF card) | yes (judge needed) |
| HotpotQA distractor | HF `hotpot_qa` `distractor/validation` parquet | 27,452,575 | **7,405** | CC-BY-SA-4.0 | yes (own paragraph pool) |
| HotpotQA fullwiki | HF `hotpot_qa` `fullwiki/validation` parquet | 28,041,820 | 7,405 | CC-BY-SA-4.0 | yes (own paragraph pool) |
| 2WikiMultihopQA | HF `voidful/2WikiMultihopQA` `dev.json` | 55,934,464 | **12,576** | Apache-2.0 | yes (own paragraph pool) |
| MuSiQue-Ans | HF `voidful/MuSiQue` `musique_ans_v1.0_dev.jsonl` | 30,439,728 | **2,417** | CC-BY-4.0 | yes (own paragraph pool) |
| MuSiQue-Full | HF `voidful/MuSiQue` `musique_full_v1.0_dev.jsonl` | 59,422,562 | (multi-paragraph) | CC-BY-4.0 | yes (own paragraph pool) |
| SealQA seal-0 | HF `vtllms/sealqa` `seal-0.parquet` | 27,086 | 111 | Apache-2.0 | yes (with web; tier-2) |
| SealQA seal-hard | HF `vtllms/sealqa` `seal-hard.parquet` | 49,875 | 254 | Apache-2.0 | yes (with web; tier-2) |
| SealQA longseal | HF `vtllms/sealqa` `longseal.parquet` | 73,288,189 | 254 | Apache-2.0 | yes (with web; tier-2) |
| BLUR | HF `PatronusAI/BLUR` | (gated) | 573 validated, 350 public (250 with answers) | MIT | gated, dataset only |

MuSiQue-Ans and HotpotQA dev sets are CC-BY-4.0/CC-BY-SA-4.0 and
include the question's own paragraph pool — this is what the
Tier-1 lane builds its retrieval index from. The 2Wiki HF mirror is
not the official distribution (the official one lives on a Dropbox
link the authors maintain) but the data content is identical and the
licence matches the Apache-2.0 in the original repo.

## 4. Tier classification (cross-referenced with Operately inventory B4xM…)

- **Tier 1 (this lane)** — public, paragraphs bundled, no web index,
  no vendor keys: HotpotQA distractor, HotpotQA fullwiki, 2Wiki,
  MuSiQue-Ans, MuSiQue-Full, FRAMES. All runnable with BM25 / dense
  index over the dataset's own paragraphs.
- **Tier 2 (after web-fold corpus lands)** — Places, People, Company,
  Publication, WebCode.
- **Tier 3 (BLOCKED)** — BrowseComp (XOR-encrypted, agentic),
  SimpleQA (judge model needed), SealQA, BLUR, WideSearch (multi-table
  evaluation; non-trivial grader), DSQA, Exa RL study.

## 5. Negative control

`scripts/negative_control.py` makes a copy of
`exa-benchmarks/data/publication.jsonl`, replaces the first byte of
row 42 with `X` (invalid JSON), and runs `loaders.load_rows("publication")`:

```
baseline: rc=0 out=OK rows=1866
corrupt:  rc=1 out=FAILED: JSONDecodeError: Expecting value: line 1 column 1 (char 0)
```

The loader fails loudly on a corrupt row (exit code 1, named exception).
After the test the file is restored byte-identically from the backup
written next to it.

## 6. Source-file provenance (downloads)

`downloads/` is empty in the repo (datasets are NOT committed). The
script that produced the files is `scripts/fetch_public_qa.py` and
`scripts/fetch_v2.py`; every `.ok` file in `downloads/` is a verified
HTTP fetch with its SHA-256 recorded in the JSON results.


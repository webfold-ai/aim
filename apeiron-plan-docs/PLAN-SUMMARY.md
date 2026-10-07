# apeiron-based retrieval engine: plan summary

## Document ids (all verified by get_document after create)

| Part | ID | Status |
|---|---|---|
| 1 Definition | CgSKAMX4VYPD7i3IIb4mTX | VERIFIED |
| 2 Where win/lose | 49Wjoq9TIQi25ASBH3zW2 | VERIFIED |
| 3 Hypotheses | ERo8UFswQlPCZ4nj9RlzQh | VERIFIED |
| 4 Proofs | CEtsX5AldtxrBOqpM31IxO | VERIFIED (possible truncation at tail) |
| 5 Staged plan | kznkJTATBOpv1sBMEv5os | VERIFIED |
| 6 Risks + Owner Decisions | D2dHnU3myqwM0KTPUUT9AA | VERIFIED |

## Task ids (all created, none started)

| Stage | Task ID | Project |
|---|---|---|
| A codec microbench | apeiron-engine-stage-a-vs-ChsRL8kwm5uf1SZg3gBG1q | corpus-and-derived-state |
| B hashtrinity swap | apeiron-engine-stage-b-C40KjebvEL0oiK4dDa8mvY | serving-web-scale-index |
| C block-max | apeiron-engine-stage-c-t-FTz72JbNjcLCTgq1ClltpT | serving-web-scale-index |
| D fieldnorm+positions | apeiron-engine-stage-d-CKp4YnbXrQNzSzwGY05OJ9 | corpus-and-derived-state |
| E refinement proof | apeiron-engine-stage-e-t-BQLPVNypU5mQdMI4xGfjk7 | iotalake-full-proof |
| F BLAKE3 dedup | apeiron-engine-stage-f-at-EmqnvzejwGpvmPTLpyvbNR | corpus-and-derived-state |

## OWNER DECISIONS (from Part 6)

1. **D1: Cell codec performance vs proof-carrier?** Decide after Stage A. If dual-lane beats LXS3 by ≥1.5x → performance story; else proof-carrier only.
2. **D2: Build block-max or adopt tantivy's?** Build our own (Stage C). Tantivy's is coupled to its bitpack format.
3. **D3: Integer-quantised BM25 or float with Float3?** Integer-quantised (Lucene impacts). Aeneas cannot extract floats.
4. **D4: Refinement proof now or after engine stabilises?** After Stages A-D. Refining a moving target doubles cost.
5. **D5: BLAKE3 dedup before 10B workload?** No. Workload-dependent; build when first 1B shard lands.
6. **D6: Adopt tantivy as tier-A engine?** Not yet. Give Stages B+C a chance first. Revisit if still >5x slower after Stage C.
7. **D7: Which project gets which stages?** corpus-and-derived-state: A,D,F; serving-web-scale-index: B,C; iotalake-full-proof: E.

## COULD NOT VERIFY

1. **Cell codec throughput**: no measurement exists; the 2x SIMD dual-lane claim is a substrate prediction (HYPOTHESIS).
2. **Block-max speedup**: the 3x p50 reduction (236→70us) is a target, not a measurement; tantivy's 12us is the empirical reference.
3. **Fieldnorm quality lift**: the +0.1 nDCG@10 is a target; no measurement on our slice.
4. **Whole-engine refinement feasibility**: SafeTableRefinement is CAPACITY-4 only; whether Aeneas can extract the full LXS3 reader is unknown.
5. **BLAKE3 dedup ratio**: no 10B-doc workload exists; the 30% reduction is SYNTHETIC.
6. **hashtrinity speedup on BM25 path**: hashtrinity benchmarks exist for hashbrown RSS, not this workload.
7. **Part 4 document tail**: possible truncation in the Operately document; core content verified.
8. **All competitor numbers**: tantivy/Lucene/Quickwit figures are from their published docs/benchmarks, not re-measured by us on our box.

## Test/clippy statement

Documentation-only task. No code changed, 0 builds, 0 tests, 0 clippy runs. Test and clippy counts: not applicable, no code diff. Baseline: none.

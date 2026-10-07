# apeiron-plan: index of documents and tasks

This directory holds the planning artefacts for the apeiron-based retrieval engine
plan. They are read-only, planning-only, and re-published to Operately after the
worker has read every cited source and signed the arc block.

| File | Operately doc id | Purpose |
|---|---|---|
| APEIRON-PART-1-DEFINITION.md | CgSKAMX4VYPD7i3IIb4mTX | §1 What an "apeiron-based retrieval engine" concretely is |
| APEIRON-PART-2-WHERE-WIN-LOSE.md | 49Wjoq9TIQi25ASBH3zW2 | §2 Where it can win, where it cannot |
| APEIRON-PART-3-HYPOTHESES.md | ERo8UFswQlPCZ4nj9RlzQh | §3 Hypotheses H1..Hn with falsifiable numbers |
| APEIRON-PART-4-PROOFS.md | CEtsX5AldtxrBOqpM31IxO | §4 Lean statements: cheap vs research |
| APEIRON-PART-5-STAGED-PLAN.md | kznkJTATBOpv1sBMEv5os | §5 Staged plan with gates, kill criteria, decision points |
| APEIRON-PART-6-RISKS-OWNER.md | D2dHnU3myqwM0KTPUUT9AA | §6 Risks + OWNER DECISIONS |

## Operately task ids

| Stage | Task id | Project |
|---|---|---|
| A: codec microbenchmark | apeiron-engine-stage-a-vs-ChsRL8kwm5uf1SZg3gBG1q | corpus-and-derived-state |
| B: hashtrinity swap | apeiron-engine-stage-b-C40KjebvEL0oiK4dDa8mvY | serving-web-scale-index |
| C: block-max pruning | apeiron-engine-stage-c-t-FTz72JbNjcLCTgq1ClltpT | serving-web-scale-index |
| D: fieldnorm+positions | apeiron-engine-stage-d-CKp4YnbXrQNzSzwGY05OJ9 | corpus-and-derived-state |
| E: refinement proof | apeiron-engine-stage-e-t-BQLPVNypU5mQdMI4xGfjk7 | iotalake-full-proof |
| F: BLAKE3 dedup | apeiron-engine-stage-f-at-EmqnvzejwGpvmPTLpyvbNR | corpus-and-derived-state |

After Operately publication, the worker writes worker_done with: document ids,
Operately task ids, OWNER DECISIONS, COULD NOT VERIFY.

# apeiron-plan: index of documents and tasks

This directory holds the planning artefacts for the apeiron-based retrieval engine
plan. They are read-only, planning-only, and re-published to Operately after the
worker has read every cited source and signed the arc block.

| File | Operately doc id (when created) | Purpose |
|---|---|---|
| APEIRON-PART-1-DEFINITION.md | <id-A> | §1 What an "apeiron-based retrieval engine" concretely is |
| APEIRON-PART-2-WHERE-WIN-LOSE.md | <id-B> | §2 Where it can win, where it cannot |
| APEIRON-PART-3-HYPOTHESES.md | <id-C> | §3 Hypotheses H1..Hn with falsifiable numbers and cheapest experiments |
| APEIRON-PART-4-PROOFS.md | <id-D> | §4 Lean statements: which are cheap, which are research, ref-cost |
| APEIRON-PART-5-STAGED-PLAN.md | <id-E> | §5 Staged plan with gates, kill criteria, decision points |
| APEIRON-PART-6-RISKS-OWNER.md | <id-F> | §6 Risks + OWNER DECISIONS list |

After Operately publication, the worker writes worker_done with: document ids,
Operately task ids, OWNER DECISIONS, COULD NOT VERIFY.

# splits/fast_decisions

Schema-compatible with Fastino's **Fast Decisions** suite. The Fastino
held-out test set is "internally generated" and not public; this
directory holds:

1. **The schema** (`schema.json`) — every row is
   `{"text": ..., "labels": [...]}`, scored exact-match (label-set
   equality) as the headline metric.
2. **Public approximations** of Fast Decisions' 17 task families
   (`*.ndjson`) — Banking77, CLINC150, HWU64, Snips, TREC-6, MMLU
   subjects, etc. Drop the public dataset's NDJSON in here (one row per
   example, label set = `[intent_name]`) and the bench runs end-to-end.
3. **A synthetic placeholder** (`example_synth.ndjson`) so the harness
   can be exercised without any external dataset.

## How to add a split

1. Acquire the dataset (HuggingFace `datasets`, the public download, or
   convert from a public benchmark).
2. Project every example to
   `{"text": <the decision input>, "labels": [<gold label(s)>]}`. One
   JSON object per line, UTF-8.
3. Write the file as `splits/fast_decisions/<task>.ndjson`.
4. Run:
   ```bash
   cargo run --release --bin compare_backends -- \
     --split splits/fast_decisions/<task>.ndjson \
     --backends reservoir,guardfold-direct,verdict-engine,gliner25-decide \
     --output results/<task>.compare.md
   ```

## On the Fastino numbers

The Fastino-published headline averages are kept verbatim in
`README.md` (decision-bench top level). They are NOT re-derived here
because the Fast Decisions test set is not public. The bench produces
its own three-column reports (quality / speed / baseline) on whatever
splits are dropped in; the comparison to the Fastino numbers is by
read, not by automated regression — the closed-form backends and the
external-model captures are scored on the same held-out splits, so a
future release of Fast Decisions can drop straight in.

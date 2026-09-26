# splits/jev_as_judge

The four synthetic splits from the JEV-as-a-Judge paper reproduction
(`guardfold/benches/jev-as-judge/splits/`):

- `hhh_alignment` — Helpful / Honest / Harmless alignment, 2 classes
- `fact_verification` — Claim + evidence → supported / refuted
- `derivation_check` — Math/logic correctness
- `elaborate_wrong_answer` — Detect confidently-wrong long answers

Format: `{"text": ..., "class": N}`. The bench's loader lifts `class`
into `labels = [vocab[class]]` so the same exact-match scorer works.

The splits themselves live in the guardfold repo (they are part of
`jev-as-judge-bench`). To run the bench on them from this crate:

```bash
cargo run --release --bin compare_backends -- \
  --split /home/ctown/projects/guardfold/benches/jev-as-judge/splits/fact_verification/test.jsonl \
  --backends reservoir,guardfold-direct,verdict-engine \
  --output results/jev-fact-verification.compare.md
```

(The jev splits carry integer `class` rather than `labels`; the harness
projects the class to a one-element label set via the per-split vocab.)

# results/

Three-column reports per backend per split. Files named
`<split_stem>.<backend>.json` plus a `.scored.ndjson` sidecar with
per-row predictions.

## What lands here

- `*.reservoir_baseline.json` — REG-4 floor
- `*.guardfold_direct.json` — Jaccard centroid
- `*.verdict_engine.json` — one-vs-rest ridge (AutoUnit-shape)
- `*.gliner25_decide.json` — Fastino GLiNER2.5-Decide (340M)
- `*.gliner25_decide_1b.json` — Fastino GLiNER2.5-Decide-1B
- `*.gliner25_multi_decide.json` — Fastino GLiNER2.5-multi-Decide
- `*.gliformer_large_v1.json` — GLiFormer large-v1
- `*.jevk5.json` — JevK5
- `*.semif.json` — SemIf
- `*.laya.json` — Laya
- `*.openjev.json` — OpenJev
- `*.anyjev.json` — Nokia AnyJev
- `*.typesafe_jev.json` — TypeSafe/Jev (publish-only)
- `*.compare.md` — the markdown comparison table from `compare_backends`

## Schema

The sidecar JSON is a `decision_bench::schema::Report`:

```json
{
  "backend": "verdict_engine",
  "split": "splits/fast_decisions/banking77.test.ndjson",
  "split_sha256": "<blake3 hex>",
  "exact_match_accuracy": 0.83,
  "set_f1": 0.86,
  "n": 3080,
  "mean_latency_us": 12.4,
  "p50_latency_us": 8,
  "p95_latency_us": 24,
  "baseline_backend": "reservoir_baseline",
  "baseline_exact_match_accuracy": 0.71,
  "delta_vs_baseline_pp": 12.0,
  "output_blake3": "<blake3 hex>",
  "generated_at": "2026-09-24T16:30:00Z"
}
```

(`split_sha256` is BLAKE3 even though the field name says SHA-256;
backwards-compatible field name, same trust — see
`src/report.rs:blake3_hex`.)

## Locking

The `output_blake3` field is the BLAKE3 of the `.scored.ndjson`
sidecar. A regression gate reads the lock and exits non-zero on
hash drift; the bench reruns without changing scores iff the lock
holds.

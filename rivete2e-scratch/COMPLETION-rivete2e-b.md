# rivete2e-b — completion note

The work for `TASK-rivete2e-b.md` is finished and committed. This file exists because the
orchestration Dispatch for it (`ctx_0e87b851576d`, then `ctx_5082df468018`) was marked
`circuit_broken` / `capability_revoked_at` seconds after each dispatch with
`last_failure: agent_prompt_stalled`, so the `worker_done` message could not be delivered —
every send is refused with `Dispatch … capability is revoked`. This note is the durable record.

- commit: `17ab13d90e150a2400bf41e9d399059c7659d264` on `sang/rivete2e`
- report: `RESULT.md`, sections **U1** and **U2** (appended; earlier sections untouched)
- no rebuilds; the binaries from the first session were reused
- the engine and actor host are stopped; `git status` is clean

## Headline numbers

**U1 — one 1-row SQLite commit is exactly the six rows the Depot model predicts.** Key level
(Depot keys are txid-keyed, so the commit is deterministic):

| family | key B | value B |
|---|---|---|
| `DELTA/{txid}/{first_pgno}/{chunk}` | 44 | 225 |
| `PIDX/{txid}/{pgno}` | 29 | 1 |
| `COMMITS/{txid}` | 36 | 38 |
| `VTX/{ts}` | 40 | 1 |
| `META/head` | 29 | 39 |
| `META/quota` | 30 | 9 |
| **total** | **208** | **313** |

There is no seventh row. The earlier `11.35 rows / 37 reads` figure was an uncontrolled slope;
with a read-only control block subtracted, one commit is **7.7 write keys** (3.87 `set`,
3.33 `atomic_op`, 0.53 `clear`) and **10.8 read keys**, of which only `depot_commit` (644 B) and
~61 B of Gasoline bookkeeping scale with the commit.

**U2 — a cold wake is a key-byte problem, not a value-encoding problem.** One cold wake of the
no-database `bench` actor writes ≈ 360 rows, ≈ 79 KB of keys and ≈ 8.4 KB of values (keys are 91 %
of the bytes), because Gasoline stores workflow history as a per-field leaf tree of tiny scalars
(`…/history/active/<iter>/<attempt>/data/<field>` → `1`, ids, `{}`, short strings), not JSON blobs.

| option | bytes | vs captured values |
|---|---|---|
| as stored | 9,506 | 100.0 % |
| CBOR / MessagePack | skipped | no module and no offline wheel on this host |
| zstd -19 per value | 13,474 | 141.7 % |
| lz4 frame per value | 18,506 | 194.7 % |
| zstd -19 over the concatenated wake | 2,595 | 27.3 % |

So the best case saves 6,911 B = **8.7 % of the wake's write traffic**, the realistic per-value
option saves nothing (it costs +54 %/+195 %), and the real lever is shortening keys — a per-family
prefix dictionary has an upper bound of ~18.3 KB, 18.8 % of key bytes.

## Caveats

Key byte lengths are estimates: `rivet-engine udb ls` prints tuple-packed keys decoded, so packed
lengths are reconstructed from the tuple layout. Value sizes are exact wherever the CLI printed
hex; decoded scalars are inferred from type. The ≈ 360-row marginal figure has no error bar (one
capture per transition). Byte counts are build-independent; the 1.2 ms engine-side commit latency
quoted in RESULT.md is DEBUG.

## Scripts

`bench-e2e/scripts/dump-db.sh` (full key-space dump via the engine CLI, `-d 20` is required),
`u1u2.sh` (U1 counters + key captures), `u2.sh` (U2 capture with a restart control), `u1_counters.py`
(control-subtracted per-name counters), `analyse.py` (families, byte accounting, encodings).
Raw captures: `bench-e2e/results/u1u2/`, `bench-e2e/results/u2/`, `bench-e2e/results/analyse.txt`.

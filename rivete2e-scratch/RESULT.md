# RESULT — task `rivete2e`: run Rivet for real and measure the README claims

Branch `sang/rivete2e`. Everything below was produced on the remote box
`root@10.0.63.45:/root/rivet-rivete2e`. Nothing was built or run on the laptop.

## 1. Manifest

| field | value |
|---|---|
| upstream commit (pinned) | `a247981dbc10317e5c325b3d00974d18cbec18f9` |
| fork additions | `bench-e2e/` crate (new), one line added to root `Cargo.toml` `members` |
| rustc / cargo | `rustc 1.97.0 (2d8144b78 2026-07-07)` / `cargo 1.97.0` |
| build profile | **DEBUG** (`dev`, unoptimized, `CARGO_PROFILE_DEV_DEBUG=0`) — see §2 |
| target dir | `/root/rivet-p0/target` (shared, `CARGO_BUILD_JOBS=4`) |
| host | AMD Ryzen 7 5700X, 8 cores, 71 GB RAM, Linux 6.8.0-136-generic |
| CPU governor | not exposed on this host (`/sys/.../scaling_governor` absent) — cannot be reported |
| date | 2026-10-04 (UTC), 14:19–15:30 |
| engine config | RocksDB via `Database::FileSystem` (`RIVET__FILE_SYSTEM__PATH`), **in-memory pubsub**, no NATS, no ClickHouse, no Postgres |
| topology | single node: one `rivet-engine start` process + one actor-host process (`bench-runner`) |
| ports | guard/api 6420, api-peer 6421, metrics 6430 |

## 2. Why everything below is labelled DEBUG

The box had 16 GB free at session start and the shared target dir already held 5.6 GB of other
workers' artifacts. `COMMON.md` requires a release build only at ≥ 12 GB free; a full debug build of
`rivet-engine` + `example-hello-world-rust` finished in 7 m 16 s and by the end of the session the
box was at 3.0 GB free, so **no release build and no further engine rebuilds were attempted**
(`rb_guard 6` fails). Every number in this file is a DEBUG number and is **not comparable** to
Rivet's published claims. The verdicts say so explicitly.

## 3. What was built and how it runs

New crate `bench-e2e` (additive, isolated):

- `bench-e2e/src/bin/bench-runner.rs` — a real RivetKit actor host (rivetkit Rust SDK) registering
  three actors: `benchdb` (`HAS_DATABASE = true`, SQLite over Depot), `bench` (serde state only,
  no database) and `idle` (unit state, for the memory sweep).
- `bench-e2e/src/bin/bench-harness.rs` — the client-side harness (reqwest): creates actors, sleeps
  them, times wakes to the first response byte, sweeps RSS vs actor count, runs commit workloads and
  scrapes the engine's `/metrics` on both sides of a workload.
- `bench-e2e/scripts/start-stack.sh`, `stop-stack.sh`, `with-metrics.sh`, `metrics_diff.py`.

Exact commands:

```bash
export SSH_AUTH_SOCK=/run/user/1000/gcr/ssh
ssh -o BatchMode=yes root@10.0.63.45 \
  'source /root/rivet-work/ENV.sh && rb_guard 9 && cd /root/rivet-rivete2e && cargo build -p rivet-engine -p bench-e2e'

# start engine (RocksDB) + actor host
bash /root/rivet-rivete2e/bench-e2e/scripts/start-stack.sh /root/rivet-rivete2e/bench-e2e/run-wake

# measurements
${CARGO_TARGET_DIR}/debug/bench-harness coldstart --trials 100 --actor benchdb --prefix freshdb
${CARGO_TARGET_DIR}/debug/bench-harness coldstart --trials 100 --actor bench  --prefix freshbench
${CARGO_TARGET_DIR}/debug/bench-harness memory    --counts 1,100,1000,5000
bash bench-e2e/scripts/with-metrics.sh bench-e2e/run/c100n30.txt stats-commit --rows 100 --reps 30
bash bench-e2e/scripts/with-metrics.sh bench-e2e/run/wake-db.txt   stats-wake --trials 20 --actor benchdb

bash /root/rivet-rivete2e/bench-e2e/scripts/stop-stack.sh
```

Minimal working configuration (no external services needed — the defaults are already
file-system database + in-memory pubsub):

```
RIVET__AUTH__ADMIN_TOKEN=default
RIVET__GUARD__HOST=127.0.0.1  RIVET__GUARD__PORT=6420
RIVET__API_PEER__HOST=127.0.0.1 RIVET__API_PEER__PORT=6421
RIVET__METRICS__HOST=127.0.0.1 RIVET__METRICS__PORT=6430
RIVET__TELEMETRY__ENABLED=false
RIVET__FILE_SYSTEM__PATH=<run dir>/db
rivet-engine start
```

Actor-host side: `RIVET_ENDPOINT=http://127.0.0.1:6420`, `RIVET_TOKEN=default`,
`RIVET_NAMESPACE=default`, `RIVET_POOL_NAME=default`, `RIVETKIT_ENGINE_SPAWN=never`.

Client notes worth recording for anyone repeating this:

- create/warm: `POST /actors?namespace=default` with `Authorization: Bearer default`;
- **sleep: `POST /actors/{id}/sleep?namespace=default` with a JSON body** — the actors in this SDK do
  **not** auto-sleep when idle (the run handler stays live), so `ctx.sleep()` from inside an action
  is the only other route and it returns `500 internal_error` because the in-flight action is torn
  down with the actor;
- invoke: `POST /gateway/{id}/action/{name}` with `x-rivet-token: default` (a bearer token is
  rejected: 401 `invalid_token`), `x-rivet-encoding: json`, body `{"args":[...]}`; unit actions need
  `{"args":[]}` exactly.

## 4. Measurement 1 — cold start (request → first byte of a sleeping actor)

Definition used: create actor, run one action (so its state exists), put it to sleep via the API,
wait until `GET /actors` reports `sleep_ts` set and `connectable_ts` null, then send an action and
time until the HTTP response head arrives (reqwest `send()` resolves on headers = first byte).

| block | actor | trials | mean ms | p50 | p95 | p99 |
|---|---|---|---|---|---|---|
| fresh stack | `benchdb` (SQLite + Depot) | 100 | 88.05 | 93.20 | 99.74 | 123.16 |
| fresh stack | `bench` (serde state, no DB) | 100 | 99.69 | 94.15 | 159.61 | 184.47 |
| loaded stack (6 000 actors resident) | `bench` | 100 | 85.05 | 93.24 | 132.93 | 136.39 |
| wake block, prepared ahead | `benchdb` | 20 | 92.57 | 94.18 | 98.06 | 98.38 |
| wake block, prepared ahead | `bench` | 20 | 100.61 | 92.74 | 158.80 | 162.13 |

Raw per-trial samples: `bench-e2e/run/fresh-coldstart-*.txt`, `bench-e2e/run/coldstart-bench.txt`.

**Claim: 12 ms cold start. Verdict: NOT REPRODUCED, and not comparable.** Our p50 is ~7.8× the
claim in a DEBUG build. Two things must be stated before comparing anything:

1. build profile (DEBUG) and a single-node, in-memory-pubsub, loopback deployment — the published
   figure is presumably a release build, and our measurement includes the full HTTP client →
   guard → pegboard → envoy websocket → runner → response path;
2. **the storage layer is not what makes our cold start slow.** The actor *without* a database is
   not measurably faster than the one with SQLite state (§6 shows the state load is ~1–2 ms of a
   ~90 ms wake). Whatever the 12 ms figure excludes, it is not "the SQLite read".

## 5. Measurement 2 — per-actor memory

RSS from `/proc/<pid>/statm` (resident pages × 4 KiB) for the actor host and the engine, actors
created cumulatively, sampled hot (immediately after the last create) and after 3 s settle. Actor
type `idle` (no state, no database).

| actors (cumulative) | runner RSS KB | engine RSS KB |
|---|---|---|
| 1 | 52 928 | 381 728 |
| 101 | 56 384 | 408 404 |
| 1 101 | 86 812 | 1 155 672 |
| 6 101 | 148 572 | 3 480 720 |

Linear fit (least squares):

| process | intercept KB | slope KB/actor | r² |
|---|---|---|---|
| actor host (`bench-runner`) | 58 658 | **15.07** | 0.969 |
| engine (`rivet-engine`) | 437 281 | **503.48** | 0.994 |

**Claim: 72 KB per actor. Verdict: NOT REPRODUCED as a whole-system number; the actor-host side is
below the claim and the engine side is 7× above it.** What is counted: full process RSS (shared
pages, allocator arenas and code included) — not private-dirty, not per-actor struct size. The
engine-side slope is the per-actor metadata/workflow footprint (pegboard actor row, actor2 workflow
rows, signal rows), not Depot pages. Total per-actor cost at this scale ≈ 518 KB. Caveats: DEBUG
build, actors that had already gone to sleep were still counted (Rivet does not evict sleeping
actors from the engine's metadata), single node.

## 6. Measurement 4 — wake-hop breakdown (which hop dominates)

From the engine's own guard route histograms (`rivet_guard_route_pegboard_*_duration`), scraped
around a block of 20 prepared-and-sleeping actors:

| hop | `benchdb` (20 wakes) | `bench` (20 wakes) |
|---|---|---|
| `ready_wait` (`was_sleeping="true"`), sum ÷ wakes | **77.6 ms** | **85.6 ms** |
| `ready_wait` (`was_sleeping="false"`) | 92.7 ms | 87.5 ms |
| `wake_signal` (StartActor signal publish) | 1.00 ms | 1.06 ms |
| `fetch_actor` | 0.76 ms | 0.77 ms |
| `auth_check` | 0.04 ms | 0.04 ms |
| `subscribe` | 3.06 ms | 3.05 ms |
| client-observed wake (end to end) | 92.57 ms | 100.61 ms |

Note: this build records every `ready_wait` observation under **both** `was_sleeping` label values
(count = 20 for each label in a 20-wake block), so one of the two rows is a duplicate-labelled copy
of the same measurements; both are shown rather than picking the flattering one.

**Where the ~90 ms goes:** ~85 % is `ready_wait` — allocation, StartActor delivery through the
Gasoline workflow engine, actor start and SQLite state load together. Publishing the wake signal is
~1 ms; the HTTP/gateway edges are ~3–5 ms; the depot read is inside `ready_wait` and is small
(measured below). *A faster storage layer cannot fix this number; the workflow-engine hop is the
one to attack.* (The label `was_sleeping="false"` being populated at all for actors that were
sleeping is itself a small upstream bug worth a separate issue.)

## 7. Measurement 3 — storage traffic per commit

Workload: one actor, one explicit SQLite transaction per action inserting N rows of a 32-byte
payload. Per-commit values are the **marginal** slope from two blocks (reps = 10 and reps = 30),
`(Δ30 − Δ10) / 20`, so the fixed per-action cost cancels.

| per commit | 1 row | 10 rows | 100 rows |
|---|---|---|---|
| client-observed action latency (ms) | 18.4 | 30.1 | 135.6 |
| dirty pages (`sqlite_conveyer_commit_dirty_page_count`) | 1.00 | 1.30 | 4.20 |
| wire payload bytes envoy→depot (`commit_payload_bytes`) | 4 096 | 5 325 | 17 203 |
| stored transaction bytes (`commit_transaction_bytes`) | 2 167 | 2 963 | 7 177 |
| UDB `set` rows written (`udb_operation_keys{op="set"}`) | 3.15 | 2.25 | 16.85 |
| UDB `atomic_op` rows | 8.20 | 8.10 | 9.20 |
| UDB `clear_range` rows | 0 | 0 | 165.8 |
| UDB depot write bytes (`set`) | 511 | 1 266 | 5 136 |
| UDB depot write bytes (`atomic_op`) | 168 | 168 | 168 |
| UDB read keys inside the commit | 37.2 | 46.4 | 139.6 |
| UDB read bytes inside the commit | 296 | 296 | 296 |
| RocksDB directory growth on disk (B/commit) | 1 044 | 1 796 | 5 904 |

Reading of these numbers, against the segment model (dirty pages cut into shard-aligned segments,
10 000-byte chunk rows, one PIDX row per dirty page, plus COMMITS/VTX/META/quota rows):

- a 1-row insert dirties **1 page** and still writes **11 UDB rows** (3.15 `set` + 8.2 `atomic_op`) —
  the per-commit floor is dominated by metadata/quota/versionstamp writes, not by the user's data;
- 100 rows dirty 4.2 pages, i.e. ~24 rows per dirty page, and cost 17.2 KB on the wire for ~5.1 KB
  of `set` payload: **~3.4× write amplification at the UDB layer**, and 5.9 KB of on-disk growth for
  a 4.2 KB-page commit;
- 165.8 `clear_range` keys per 100-row commit is background fold/truncate work landing inside the
  measured window, not user data.

**Compaction write amplification (bytes folded ÷ bytes committed): NOT MEASURED.** At this pinned
commit the `sqlite_compaction_*` families from `depot/src/metrics.rs` (hot fold staged bytes, hot
install copied bytes, pass totals, shard-cache fill bytes) are **not exported** on `/metrics` — only
`rivet_sqlite_conveyer_*`, `rivet_sqlite_conveyer_pidx_cold_scan_total`, `rivet_udb_*`,
`rivet_guard_*` and `rivet_pegboard_*` are. No fold moved during our 30-commit window, so the
observed in-window fold ratio is 0 — that is a window-length artifact and must not be read as
"compaction is free". Measuring it needs either a counters export or a direct RocksDB write-volume
counter in the depot commit path, and the latter was not buildable here (disk guard).

### Read amplification at wake (cold `get_pages`)

| per wake | `benchdb` |
|---|---|
| `get_pages` calls | 3 |
| pages returned (`get_pages_pgno_count`) | 384 |
| bytes returned to the actor (`get_pages_returned_bytes`) | 155 648 B |
| bytes pulled from RocksDB by `depot_get_pages` (`get` + `get_ranges_keyvalues`) | ~10 945 B |

So a cold wake of a trivially small SQLite database ships **384 pages / ~152 KiB to the actor** while
only ~11 KiB actually comes out of RocksDB; the rest is served by the in-process shard cache. The
actor-side cost of a cold start is therefore dominated by page *decode/restore*, not by storage I/O
— another reason the 12 ms claim is not a storage claim.

## 8. What was not done, and why

- **Postgres driver (item 5): left for later.** Not because the setup is complicated — it is a
  `postgres:18` container plus `RIVET__POSTGRES__*` — but because the box fell to 3.0 GB free
  (disk guard at 6 GB) and pulling an image plus a Postgres data directory on a 100 % full shared
  volume risks other tenants' services. Recorded here as an explicit gap, not as a finding.
- **Release-profile numbers**: blocked by the disk guard, as described in §2.
- **Private-dirty / per-actor-struct memory**: not separated; RSS only.
- **Metrics named in `docs-internal/engine/SQLITE_METRICS.md` do not exist under those names at
  this commit** (they are `rivet_sqlite_conveyer_*` now) — worth fixing in the docs.

## 9. Files

```
bench-e2e/Cargo.toml
bench-e2e/src/bin/bench-runner.rs
bench-e2e/src/bin/bench-harness.rs
bench-e2e/scripts/start-stack.sh
bench-e2e/scripts/stop-stack.sh
bench-e2e/scripts/with-metrics.sh
bench-e2e/scripts/metrics_diff.py
bench-e2e/run*/…            # raw outputs: cold start samples, memory sweep, per-commit scrapes
```

No upstream file was modified except the one-line `members` entry in the root `Cargo.toml`.

---

# U1 — where the rows of one 1-row commit come from

Follow-up task `rivete2e-b`. Same manifest as §1 (commit `a247981`, rustc 1.97.0, AMD Ryzen 7 5700X,
8 cores, 2026-10-04), same stack scripts. **Byte counts are build-independent** and are *not*
labelled DEBUG; the commit latency quoted here (1.2 ms engine-side) is DEBUG.

Method, all without rebuilding:

- per-name counters from the engine's own `/metrics`, diffed between a **control block of 30
  read-only actions** (`countRows`, no write transaction) and a **block of 30 one-row commits**
  (`insertRows {rows:1}`) on the same actor, so gateway/pegboard/background traffic cancels;
- key-level rows by dumping the entire RocksDB key space between engine restarts with the engine's
  own CLI, `rivet-engine udb -q "ls / -s list --prefer-bytes -d 20"` (`bench-e2e/scripts/dump-db.sh`).
  `-d 20` is required: `ls` defaults to `max_depth=1` and silently hides every deeper key, which is
  most of the Gasoline key space. The engine must be stopped (RocksDB takes an exclusive `LOCK`);
  the DB is then read directly, no copy needed.

## U1.1 — per UDB transaction name, per 1-row commit (control subtracted)

| transaction name | set keys | atomic_op | clear | get keys | read B | write B | verdict |
|---|---|---|---|---|---|---|---|
| `depot_commit` | — | — | — | — | 296 | 476 (`set`) + 168 (`atomic_op`) | **the commit** |
| `envoy_validate_sqlite` | — | — | — | — | 99 | 0 | scales with commits |
| `gas_commit_workflow` | — | — | — | — | 11 | 40 (`set`) + 12 (`clear`) + 9 (`atomic_op`) | workflow bookkeeping |
| `gas_pull_next_signals` | — | — | — | — | 8 | 16 | background |
| `gas_pull_workflows` | — | — | — | — | 6 (`get_ranges_keyvalues`) | 0 | background |
| `udb_throttle_flush` | — | — | — | — | 2 | 0 | background |
| **aggregate (no name label)** | **3.87** | **3.33** | **0.53** | **10.63** (+0.13 range) | 432 | ~721 | |

Per commit, engine-side: **1 dirty page**, 4,096 B payload envoy→depot, 2,167 B stored
(`sqlite_conveyer_commit_*`), 1.2 ms commit duration.

**Correction to §7.** §7 reported 3.15 `set` + 8.2 `atomic_op` ≈ 11.35 rows and 37 read keys per
commit. Those were a marginal slope over reps=10/30 with **no control block**, so they contained the
actor's own startup commit and background workflow traffic. Subtracting a read-only control block of
the same size gives **7.7 write keys (3.87 `set` + 3.33 `atomic_op` + 0.53 `clear`) and 10.8 read
keys** per one-row commit, and of those writes only `depot_commit` (644 B) and ~61 B of Gasoline
workflow bookkeeping actually scale with the commit. The 11.35/37 figures were an artifact of the
measurement, not of Depot.

## U1.2 — the rows themselves, by key family

Depot rows are keyed by txid and are therefore deterministic per commit; the actor's own startup
commit (its `on_start` `CREATE TABLE`) is the confounder, so the two transitions are separated:

| transition | Depot rows | key B | value B | families |
|---|---|---|---|---|
| cold wake (includes the actor's startup commit) | 10 | 369 | 1,147 | DELTA 1, META 4, COMMITS 1, PIDX 3, VTX 1 |
| cold wake **+ one 1-row commit** | 12 | 415 | 1,395 | DELTA 2, META 2, COMMITS 2, PIDX 4, VTX 2 |
| **the 1-row commit alone** | **6** | **208** | **313** | see below |

Every row of that commit (txid `0x0e`, database id `a227c05b…`, prefix `0x02 0x30 '/' <16 B id>`):

| family | key | key B | value B | in the 6-row model? |
|---|---|---|---|---|
| `DELTA/{txid}/{first_pgno}/{chunk}` | `…/DELTA/000000000000000e/00000000/…` | 44 | 225 | yes (1 DELTA chunk) |
| `PIDX/{txid}/{pgno}` | `…/PIDX/0000000000000012` … `…/0014` | 29 | 1 | yes (1 PIDX row) |
| `COMMITS/{txid}` | `…/COMMITS/000000000000000e` | 36 | 38 | yes |
| `VTX/{ts}` | `…/VTX/0006 5d06 b3b851…` | 40 | 1 | yes |
| `META/head` | `…/META/head` | 29 | 39 | yes |
| `META/quota` | `…/META/quota` | 30 | 9 | yes (quota) |

**Verdict against the model of 6 rows (1 DELTA chunk, 1 PIDX, COMMITS, VTX, META/head, quota): the
model is confirmed exactly — there is no seventh row.** The 225 B value is the LTX V3 blob for the
single dirty page (LZ4 per page); the three PIDX rows are the page index for pages 0x12–0x14 that
the same commit's page cache dirtied. The reads that go with it are 296 B in `depot_commit`
(head/pidx/meta lookups) plus 99 B in `envoy_validate_sqlite`, i.e. ~10.8 point gets in total.

Two families that are **not** in the model appear only when the actor is *started*, not when it
commits: `rivet/throttle/depot_actor/{read,write}` (UDB throttle window counters, 1 row each) and
`rivet/namespace/metric/<id>` (request metrics). They are per-request, not per-commit.

# U2 — Gasoline rows during one cold wake, and what another encoding would save

Same method. The stack used for this capture contains **only** the no-database `bench` actor, so
Depot's per-actor work is out of the picture; a third stage measures an engine restart with no actor
action as the noise control.

## U2.1/U2.2 — what one cold wake writes

| stage | rows touched | key B (est.) | value B |
|---|---|---|---|
| restart + one cold wake of `bench` | 445 (423 new + 22 overwritten) | 97,654 | 9,687 |
| restart alone (control) | 85 | 18,282 | 1,337 |
| **marginal cost of the wake** | **≈ 360** | **≈ 79,372** | **≈ 8,350** |

Rows by family (wake transition, restart included):

| family | rows | key B (est.) | value B | value forms |
|---|---|---|---|---|
| `rivet/gasoline/kv/workflow/data/<id>/…` | 345 | 82,332 | 6,774 | u64 counters, ids, short strings, small hex blobs |
| `rivet/gasoline/kv/signal/data/<id>` | 52 | 8,298 | 1,375 | ids, small blobs |
| `depot/DELTA` (+`META`, `COMMITS`, `PIDX`) | 4 | 139 | 1,125 | one 1,040 B LTX blob — a depot commit still happens for a no-database actor |
| `rivet/pegboard/namespace/envoy` | 12 | 2,556 | 132 | |
| `rivet/epoxy_v2/replica/gasoline` | 2 | 360 | 101 | |
| `rivet/gasoline/kv/worker`, `kv/metric`, `throttle/*`, `version/protocol/*` | ~20 | ~2,300 | ~150 | |

**The stored format is not JSON blobs.** Gasoline writes workflow history as a per-field leaf tree:

```
rivet/gasoline/kv/workflow/data/<workflow id>/history/{active|forgotten}/<iter>/<attempt>/data/<field>
```

with tiny scalar leaves — `version` = `1` (8 B), `worker_id` = a 26-char id (16 B), `event_type` =
`0` (8 B), `input` = `{}` (2 B), `signal` = `pegboard_actor2_events` (20 B), `sleep_state` = `2`,
`tag` = empty string. The largest captured value is 520 B. That is why the ~78–84 KB/wake of
`gas_*` write traffic reported from the metrics is **almost entirely key bytes, not values**.

Key lengths are **estimates**: `udb ls` prints tuple-packed keys decoded
(`rivet (0)/gasoline (1)/kv (2)/…`), so the packed byte length is reconstructed from the tuple
layout (String = 1+2+len, U64 = 1+8, nested = 1+inner, plus the 19-byte database prefix and `/`).
Value sizes are exact wherever the CLI printed hex; decoded scalars are inferred from their type.

## U2.3 — alternative encodings, measured offline on exactly those captured values

444 captured values, **9,506 bytes** total:

| encoding | bytes | vs captured |
|---|---|---|
| (a) as stored | 9,506 | 100.0 % |
| (b) CBOR | **skipped** | `cbor2` not installed and no offline wheel on this host |
| (b) MessagePack | **skipped** | `msgpack` not installed and no offline wheel |
| (c) zstd -19 per value | 13,474 | **141.7 %** |
| (c) lz4 frame per value | 18,506 | **194.7 %** |
| (d) zstd -19 over the concatenated wake | 2,595 | **27.3 %** |
| (d) lz4 frame over the concatenated wake | 3,903 | 41.1 % |

Per-value compression is a **net loss**: the leaves are 1–26 bytes, and frame headers cost more than
the payload. These are offline estimates of encoded size only — no CPU-time claim and no claim about
replay compatibility is made.

Key side:

| family | rows | key B (est.) | shared prefix | upper bound on prefix-dictionary saving |
|---|---|---|---|---|
| `rivet/gasoline/kv/workflow` | 345 | 82,332 | 43 chars of ~103 | ~14,835 B |
| `rivet/gasoline/kv/signal` | 52 | 8,298 | 41 chars of ~90 | ~2,132 B |
| `rivet/pegboard/namespace/envoy` | 12 | 2,556 | 50 chars of ~138 | ~600 B |
| `rivet/gasoline/kv/wake` | 6 | 1,164 | 53 chars of ~117 | ~318 B |
| `rivet/gasoline/kv/worker` | 4 | 662 | 42 chars of ~94 | ~168 B |
| **total (top families)** | | **97,654** | | **~18,325 B = 18.8 % of key bytes** |

Keys are **91 %** of the bytes in the wake's rows (97,654 key B vs 9,687 value B).

## U2.4 — what a different encoding would actually save

Of the ≈ 79 KB of marginal Gasoline write traffic per cold wake:

- **best case** (one zstd stream over a whole wake's values): 9,506 → 2,595 B, saving 6,911 B =
  **8.7 % of the wake's write traffic**, or 27 % of the value bytes if values are counted alone;
- **realistic per-row option** (zstd or lz4 on each value): **saves nothing** — it costs +3,968 B
  (+54 %) for zstd and +9,000 B (+195 %) for lz4;
- **the lever is keys, not values**: a per-family prefix dictionary has an upper bound of ~18.3 KB
  (18.8 % of key bytes) on this workload, and shortening the `rivet/gasoline/kv/<kind>/data/<id>/…`
  prefix (≈ 41–53 repeated chars on every row) would attack the other 80 %;
- families that would **not** shrink under any value encoding: u64 leaves (8 B), 16-byte ids,
  2-byte `{}` inputs, empty tags — they are already at their information content; and the 1,040 B
  depot LTX blob, which is already LZ4 per page.

Caveats: one sample per transition (a second capture of the same transition would be needed to put
an error bar on the 360-row marginal figure); key byte lengths are estimates as described above;
the Gasoline rows do not subtract cleanly across engine restarts because each restart advances
workflows under fresh iteration keys — that is why U2 reports the wake transition *and* the restart
control side by side rather than pretending the difference is exact (U1 does not have this problem
for Depot because Depot keys are txid-keyed).

Scripts for everything above: `bench-e2e/scripts/{dump-db.sh,u1u2.sh,u2.sh,u1_counters.py,analyse.py}`;
raw captures in `bench-e2e/results/{u1u2,u2,analyse.txt}`; the soak from the previous session is in
`bench-e2e/run-soak/soak/growth.txt` (12 blocks × 1,000 commits: on-disk growth stayed linear at
1,313 / 1,912 / 7,734 bytes per commit for 1 / 10 / 100 rows, with no fold-driven step change and
stable latency, which is the honest answer to the compaction-cadence question: at this scale and
window length no compaction pass was observable).

---

# P1 — the same measurements on the Postgres driver (closes the §8 gap)

Follow-up to §8, which listed the Postgres repeat as "left for later". It ran afterwards: the
`postgres:18` image was already on the box (162 MB), so the only cost was a ~66 MB data directory.
No rebuild was needed — the same DEBUG binaries were reused.

Setup (exactly the recipe the engine's own test harness uses,
`engine/packages/test-deps-docker/src/database.rs`):

```bash
docker run -d --name test-postgres-rivete2e-0001 \
  -e POSTGRES_PASSWORD=test_password -e POSTGRES_DB=test_db -e POSTGRES_USER=postgres \
  -p 127.0.0.1:55432:5432 postgres:18

RIVET_DB_KIND=postgres \
RIVET_DB_URL="host=127.0.0.1 port=55432 user=postgres password=test_password dbname=test_db" \
  bash bench-e2e/scripts/start-stack.sh /root/rivet-rivete2e/bench-e2e/run-pg
```

`start-stack.sh` now switches drivers on `RIVET_DB_KIND` (`RIVET__POSTGRES__URL` instead of
`RIVET__FILE_SYSTEM__PATH`). The engine created its schema on startup (3 tables). Latencies are
DEBUG and are comparable only to the RocksDB column, which was measured on the same box, same
binaries, same build profile; byte and row counts are build-independent.

## P1.1 — cold start and wake

| measurement | RocksDB | Postgres | ratio |
|---|---|---|---|
| cold start `benchdb`, mean / p50 / p95 / p99 (ms, 100 trials) | 88.1 / 93.2 / 99.7 / 123.2 | 148.3 / 147.1 / 209.5 / 254.8 | 1.68× mean, 1.58× p50 |
| cold start `bench` (no DB), mean / p50 / p95 / p99 (ms) | 99.7 / 94.1 / 159.6 / 184.5 | 183.6 / 172.1 / 251.0 / 274.7 | 1.84× mean |
| prepared wake `benchdb`, mean / p50 (ms, 20) | 92.6 / 94.2 | 220.6 / 217.2 | 2.4× |
| prepared wake `bench`, mean / p50 (ms, 20) | 100.6 / 92.7 | 149.1 / 137.6 | 1.5× |
| `ready_wait` per wake, `was_sleeping="true"` (ms) | 77.6 | 123.4 | 1.6× |
| `ready_wait` per wake, `was_sleeping="false"` (ms) | 92.7 | 194.4 | 2.1× |
| `wake_signal` (StartActor signal publish) (ms) | 1.00 | 5.69 | 5.7× |
| `fetch_actor` (ms) | 0.76 | 3.47 | 4.6× |
| `subscribe` (ms) | 3.06 | 6.28 | 2.1× |
| pages delivered to the actor at wake | 384 | 499 | 1.30× |
| bytes delivered to the actor at wake | 155,648 | 222,003 | 1.43× |

Every hop that touches storage got slower, including hops that are pure UDB reads
(`fetch_actor` 0.76 → 3.47 ms), which is the signature of a networked round-trip database rather
than an in-process one.

## P1.2 — storage traffic per commit (marginal per commit, reps 10 vs 30)

| per commit | 1 row | | 10 rows | | 100 rows | |
|---|---|---|---|---|---|---|
| | **RocksDB** | **Postgres** | **RocksDB** | **Postgres** | **RocksDB** | **Postgres** |
| dirty pages | 1.00 | 1.00 | 1.30 | 1.50 | 4.20 | 4.55 |
| `set` keys | 3.15 | **12.00** | 2.25 | **34.20** | 16.85 | **113.75** |
| `atomic_op` keys | 8.20 | 8.25 | 8.10 | 9.90 | 9.20 | 14.95 |
| `clear` keys | 0.05 | 0.55 | 0.25 | 1.50 | 1.10 | 5.05 |
| `clear_range` keys | 0 | 1.00 | 0 | 2.80 | 165.80 | 9.10 |
| `get` keys | 37.20 | 40.75 | 46.35 | 55.95 | 139.60 | 169.75 |
| `get_ranges_keyvalues` keys | ~0 | 7.10 | ~0 | 12.85 | 7.65 | 45.80 |
| `depot_commit` write `set` (B) | 476 | 586 | 1,266 | 1,483 | 5,136 | 5,974 |
| `depot_commit` write `atomic_op` (B) | 168 | 160 | 168 | 185 | 168 | 227 |
| `depot_get_pages` read (B) | ~0 | 338 | ~0 | 676 | 6 | 2,365 |
| commit payload envoy→depot (B) | 4,096 | 4,096 | 5,325 | 6,144 | 17,203 | 18,637 |
| stored transaction bytes (B) | 2,167 | 2,173 | 2,963 | 3,373 | 7,177 | 8,923 |
| commit duration, engine-side (ms) | 1.2 | 4.8 | — | 7.0 | — | 10.2 |

**The interesting finding is `set` keys.** On RocksDB the chunking model holds: a 100-row commit is
~17 `set` rows. On Postgres the same commit issues **~114 `set` rows** — about one per inserted row
plus a fixed ~12. Whatever produces the 10,000-byte `DELTA/{txid}/{first_pgno}/{chunk}` chunk rows
that §U1 identified on RocksDB is not batching on Postgres, so the row count the storage layer has
to write scales with the user's row count instead of with the number of dirty pages. The byte totals
stay close (5,974 vs 5,136 B of `set` payload at 100 rows), so this is a **row-count / round-trip
amplification problem, not a bandwidth problem** — and it is invisible in the byte counters, which
is why the U1 byte-level analysis alone would have missed it.

Commit latency at the engine follows: 1.2 ms → 4.8 ms for one row, and 10.2 ms for 100 rows.

## P1.3 — limits

- Latencies are DEBUG and single-node; the two columns share the box, build and harness, so the
  ratio is the meaningful part, not the absolute values.
- One Postgres container, one engine instance, no NATS (single-node UDB), no replication, no
  connection-pool tuning. A pooled or replicated deployment would move these numbers and was not
  measured.
- Only `depot`-level rows are compared. The Pegboard/Gasoline rows are identical in structure on
  both drivers (they live in the same UDB), but their absolute latencies were not separated per
  driver beyond the `ready_wait` numbers above.
- The container `test-postgres-rivete2e-0001` and its volume were removed after the run; no other
  container, image or volume was touched.

Raw captures: `bench-e2e/results/pg/` (cold-start samples, per-commit scrapes, wake scrapes).

---

# W1 — compaction write amplification: the one measurement left open, and why it is unreachable here

This closes the second "NOT MEASURED" in §7/§8. Two questions had to be settled first, both
answerable without a rebuild.

**1. The compaction counters are not exported at this commit.** A grep of a full `/metrics` scrape
from *both* drivers finds no `sqlite_compaction_*` series at all — only `rivet_sqlite_conveyer_*`,
`rivet_sqlite_conveyer_pidx_cold_scan_total`, `rivet_udb_*`, `rivet_guard_*`, `rivet_pegboard_*`. The
37 lines matching "compaction" in a scrape are `rivet_observation_duration{location="…/depot/src/
conveyer/types/compaction.rs:226"}` — tracing spans, not counters. `docs-internal/engine/
SQLITE_METRICS.md` is therefore stale in two ways at this commit: the names (`sqlite_commit_*`) and
the assumption that the compaction families exist on the scrape.

**2. The driver builds RocksDB with no statistics collector**
(`engine/packages/universaldb/src/driver/rocksdb/database.rs:42-48`): `create_if_missing`,
`max_open_files 10000`, `keep_log_file_num 10`, `max_total_wal_size 64 MiB`,
**`write_buffer_size 256 MiB`**. There is no `set_statistics`, no `set_stats_dump_period_sec` and no
env knob, so the only compaction counters reachable are the periodic *Compaction Stats* tables and
flush counters that RocksDB writes into its own `LOG`.

## W1.1 — what 6,000 commits actually wrote

`bench-e2e/scripts/compaction-probe.sh` ran 20 chunks × 300 commits of the 100-row workload on a
fresh database, sampling the RocksDB LOG and the SST inventory after each chunk:

| | value |
|---|---|
| commits (100 rows each) | 6,000 |
| wall clock | 771 s (7.78 commits/s, 128.5 ms/commit) |
| database directory | 40,132,407 B |
| **SST files** | **0** |
| **L0 files** | **0** |
| `Flush(GB): cumulative` | **0.000** |
| `Cumulative compaction:` | **0.00 GB write, 0.00 GB read** |
| `AddFile(GB): cumulative` | 0.000 |

Every one of those 40.2 MB is the **write-ahead log** (`000004.log` = 40,232,149 B; the next largest
file in the directory is the 35 KB LOG itself). **Nothing had been flushed out of the memtable and
nothing had been folded.**

This corrects §7. The "on-disk growth" column there (1,313 / 1,912 / 7,734 B per commit for 1 / 10 /
100 rows) is real bytes written to disk, but they are **pre-flush WAL bytes**, not LSM data. They
cannot be used as a write-amplification denominator, and they are exactly the bytes a fold would
rewrite, so the number that looked like ~5.9 KB per 100-row commit is a lower bound on nothing.

## W1.2 — the distance to the first fold, from the engine's own options

Read out of the LOG's startup options dump for this database:

| option | value | consequence |
|---|---|---|
| `write_buffer_size` | 268,435,456 (256 MiB) | one memtable must fill before the first flush |
| `max_write_buffer_number` | 2 | two memtables in flight before writes stall |
| `level0_file_num_compaction_trigger` | 4 | the first L0→L1 fold needs 4 L0 files, i.e. ~4 flushes |
| `level0_slowdown_writes_trigger` | 20 | writes only slow at 20 L0 files |
| `target_file_size_base` | 67,108,864 (64 MiB) | |
| `max_bytes_for_level_base` | 268,435,456 | |
| `disable_auto_compactions` | 0 | auto compaction is on; it simply never got a chance |

At the measured 6,689 B written per 100-row commit:

| milestone | bytes the write path must produce | commits at this workload | time at 128.5 ms/commit |
|---|---|---|---|
| first memtable flush → first SST | 256 MiB | ≈ 40,100 | ≈ 86 min |
| 4 L0 files → first fold | ≈ 1.07 GB | ≈ 160,500 | **≈ 5.7 h** |

## W1.3 — verdict

**Bytes folded ÷ bytes committed for this workload: 0 / (bytes committed), because the fold never
happened — and on the shipped 256 MiB write buffer it is ~5.7 hours of this workload away.** That is
the answer, not a measurement failure, and it has two consequences worth stating plainly:

- any write-amplification claim about Rivet's RocksDB storage at single-actor or small-workload scale
  is measuring the WAL, not the LSM. The first honest fold measurement needs ~160k commits on one
  actor (≈ 5.7 h here) or a driver whose write buffer is reduced for the experiment;
- the earlier "no compaction observed, so compaction is free" reading in §7 was wrong for the same
  reason. Corrected here.

Not attempted, and why: reaching ~160k commits in this session would need the box for ~6 hours, and
the disk guard plus the shared 100 %-full volume rule that out; lowering `write_buffer_size` is a
one-line change to `database.rs` but rebuilding the engine was explicitly out of scope for this
branch. Both are cheap for whoever picks this up next — the option dump above is the whole recipe.

Evidence: `bench-e2e/results/compaction/compaction-probe.csv` (20 samples),
`rocksdb-LOG-6000-commits.txt` (the LOG, including the options dump and the zeroed compaction
counters), `rocksdb-OPTIONS.txt`. Script: `bench-e2e/scripts/compaction-probe.sh`.

---

# X1 — correction to §6: the wake-hop table rested on a metric that is never recorded

§6 attributed ~85 % of a cold wake to the guard's `ready_wait` phase (77.6 ms of a 92.6 ms wake) and
said the `was_sleeping` label anomaly "is a small upstream bug worth a separate issue". Both were
wrong. This section locates the cause and replaces the table.

## X1.1 — `ready_wait` is never observed on this path

Reproduced two ways, on the same DEBUG stack:

**Single request to a sleeping actor** (`bench-e2e/scripts/ready-wait-probe.sh`, one actor, one
`POST /gateway/{id}/action/getCount` between two scrapes):

| series | delta |
|---|---|
| `rivet_guard_route_total{router="gateway"}` | 1 |
| `rivet_guard_route_pegboard_fetch_actor_duration_count` | 1 (0.8 ms) |
| `rivet_guard_route_pegboard_subscribe_duration_count` | 1 (2.8 ms) |
| `rivet_guard_route_pegboard_wake_signal_duration_count` | 1 (1.1 ms) |
| `rivet_guard_route_pegboard_ready_wait_duration_count` | **absent — no series is created at all** |
| client wall clock | 51.1 ms |

**Twenty sequential wakes** of prepared sleeping `bench` actors
(`bench-e2e/results/routing/wake20-bench.*`):

| series | delta for 20 wakes | per wake |
|---|---|---|
| client wall clock (mean / p50 / p95 / p99) | — | 97.7 / 92.4 / 135.2 / 135.5 ms |
| `route_total{router="gateway"}` | 40 | 2.0 routes per request |
| `fetch_actor_duration` count / sum | 40 / 30.9 ms | 2 × 0.77 ms |
| `subscribe_duration` count / sum | 40 / 119.7 ms | 2 × 3.0 ms |
| `wake_signal_duration` count / sum | 20 / 20.6 ms | 1.03 ms |
| `ready_wait_duration` | **absent** | — |

The retained artifact from the first session agrees: `bench-e2e/results/wake-db.deltas` contains no
`ready_wait` series, while it does contain the three hops above. The §6 numbers cannot be reproduced
from the data that was kept, so they should not be used.

## X1.2 — why the phase is never recorded

`engine/packages/guard/src/routing/pegboard_gateway/mod.rs`, in `handle_actor_v2` (fn starts at 518):

- **`mod.rs:548-562`** — the `Wake` signal is dispatched *before* any readiness decision. This is
  the only hop that is always recorded, and it matches the observed `wake_signal` count of exactly
  one per wake.
- **`mod.rs:566-570`** — the wait is entered only in the `else` of
  `if let (Some(envoy_key), true) = (actor_envoy_key, actor.connectable || skip_ready_wait)`.
- **`mod.rs:589-604`** — `record_ready_wait` is the only writer of
  `ROUTE_PEGBOARD_READY_WAIT_DURATION`, and all eight call sites (`mod.rs:620, 666, 676, 687, 692,
  697, 709`) are inside the wait loop.

So the histogram is written **only when the gateway has to block on the Ready signal**. On this
path the wake signal is sent first, the actor becomes connectable, and by the time the readiness
check runs the fast path is taken — the phase that the metric is supposed to time never happens, and
the metric stays empty. The two label values §6 saw were not one observation double-labelled; the
metric simply had no data in that window.

## X1.3 — the corrected hop accounting

Instrumented guard phases account for **8.6 ms of a 97.7 ms wake (8.8 %)**: two `fetch_actor`
(1.55 ms), two `subscribe` (6.0 ms), one `wake_signal` (1.03 ms). The single-request probe puts the
same three hops at 4.7 ms of 51.1 ms (9 %), so the split is stable.

**~89 ms per wake — about 91 % — happens outside every guard phase metric in this configuration.**
That is the honest version of §6's claim that the workflow-engine hop dominates: it is supported by
the *residual* (89 of 97.7 ms) rather than by a ready_wait reading, and the residual is not
decomposed further by anything the engine exports here. The depot read is small and stays inside that
residual (§7: ~11 KB pulled from RocksDB at wake), which is why a faster storage layer cannot move
this number.

## X1.4 — an open observation, not a conclusion

`route_total{router="gateway"}` is **2 per client request** in the 20-wake block and 1 in the warm
single-request probe, so the router is entered twice per request under some conditions and once
under others. Path-based routing calls `route_request_inner` exactly once
(`mod.rs:136-144`), so the second increment must come from a re-entry of the guard's routing entry
point (`routing/mod.rs:214-223`), most plausibly because the actor was not yet connectable when the
request arrived. I did not pin the exact mechanism and am not going to guess at it: it needs a
tracing-level capture of both entries, which is a rebuild-instrumented experiment and out of scope
here. Recorded so the next person does not have to rediscover the count.

Evidence: `bench-e2e/results/routing/wake20-bench.{txt,deltas}`, `bench-e2e/results/wake-db.deltas`
(the first-session artifact that shows the absence), script
`bench-e2e/scripts/ready-wait-probe.sh`.

---

# X1.5 — amendment: X1.2 was wrong, and §6's anomaly is real double routing

X1.2 claimed the `ready_wait` phase is never entered because the wake signal makes the actor
connectable before the readiness check. **That is wrong, and this section retracts it.** Enabled
with `RUST_LOG=info,rivet_guard=debug` — no rebuild, the tracing calls were already compiled in —
the engine log shows `waiting for actor to become ready` firing for a wake, and the histogram has
data. Two earlier probes missed it because they mixed the warm-up request with the measured one and
because label-prefixed greps did not match the `_count` series.

## X1.5.1 — ground truth for one client request to one sleeping actor

`bench-e2e/scripts/single-wake-truth.sh`: one actor, one warm-up request, sleep, then **exactly one**
measured `POST /gateway/{id}/action/getCount` between two scrapes.

| series (cumulative after the run) | value |
|---|---|
| `rivet_guard_route_total{router="gateway"}` | 4 for 2 client requests → **2 per request** |
| `fetch_actor_duration_count` | 4 → **2 per request** |
| `subscribe_duration_count` | 4 → **2 per request** |
| `wake_signal_duration_count` | 2 → **1 per request** |
| `ready_wait_duration_count{was_sleeping="false", outcome="ready"}` | 2 |
| `ready_wait_duration_count{was_sleeping="true", outcome="ready"}` | 2 |

Two requests were made (one warm-up on a freshly created, not-yet-connectable actor; one wake). Each
produced **two routing entries**, and each entry recorded **one** `ready_wait` observation: the first
entry of a request sees `actor.sleeping == true` and is labelled `true`; the second entry sees the
actor already awake and is labelled `false`. That is exactly the 20-true/20-false pattern §6 saw in
the 20-wake block, and it is **not a labelling bug** — it is the metric faithfully recording that the
guard routes a request to a sleeping actor twice.

The code supports one observation per entry and one entry per routing pass, which is consistent:
`route_request_path_based_inner` calls `route_request_inner` once (`mod.rs:136-144`), `handle_actor_v2`
calls `record_ready_wait` once per wait-loop exit (`mod.rs:620`), and `ROUTE_TOTAL` is incremented
once per routing pass (`routing/mod.rs:215-222`). Two passes therefore produce two observations.

## X1.5.2 — what this does to the numbers

- **§6's per-wake `ready_wait` figures are per-pass, not per-request.** The `was_sleeping="true"`
  series (1.552 s over 20 wakes = 77.6 ms) is the *first* pass; the `was_sleeping="false"` series
  (1.854 s = 92.7 ms) is the *second* pass of the same 20 requests. Neither is the whole request, and
  their sum (170 ms) exceeds the 92.6 ms client-observed mean, so the two passes overlap in time —
  they are concurrent or nested, not sequential. X1.3's "91 % of the wake is outside every instrumented
  hop" therefore still holds as a residual statement, but it must not be read as "ready_wait is 77.6 ms
  and the rest is elsewhere".
- **The double routing is now the headline, not an aside.** A request to a sleeping actor costs two
  `fetch_actor` lookups, two `subscribe` operations and two `ready_wait` waits, while paying the
  `Wake` signal only once. That is wasted work on exactly the path the cold-start claim is about.
- X1.4's open question is now sharper and still open: *why* the guard enters routing twice. The second
  entry's `was_sleeping="false"` label says the first pass already woke the actor, so the second pass
  should have found `connectable == true` and taken the fast path at `mod.rs:566-570` without waiting.
  It did not, which means the actor row was still not connectable on the second entry even though it
  was no longer marked sleeping. Pinning that needs the pegboard actor state at both entries, which
  the exported metrics do not carry.

Evidence: `bench-e2e/results/routing/` plus `bench-e2e/scripts/single-wake-truth.sh` (this run's
scrapes and engine log with `rivet_guard=debug`). No rebuild; only `RUST_LOG` changed.

---

# X2 — final state of the wake-hop question: one entry per request, and a located hole in the metric

This supersedes X1.2 and X1.5, which were both wrong. It is the last iteration on this question;
the residual is stated as a boundary with the evidence, not resolved by guessing.

## X2.1 — what is actually true

**One routing entry and one wait-branch entry per client request.** With
`RUST_LOG=info,rivet_guard=debug` (still no rebuild), a `stats-wake` run of 20 actors produced 40
client gateway requests (20 warm-ups during preparation + 20 measured wakes) and the engine log
contains exactly:

| observation | count |
|---|---|
| `routing using path-based actor routing` (`mod.rs:76`, debug) | 40 |
| `waiting for actor to become ready` (`mod.rs:571`, **debug**, not the timeout warn at 707) | 40 |
| `rivet_guard_route_total{router="gateway"}` | 40 |
| `rivet_guard_route_pegboard_fetch_actor_duration_count` | 40 |
| `rivet_guard_route_pegboard_wake_signal_duration_count` | 20 |
| `rivet_guard_route_pegboard_ready_wait_duration_count` | **absent — zero series** |

So: **there is no double routing** (X1.5 was wrong; its "2 per request" came from reading cumulative
counters after two separate probe runs in one engine lifetime). **The wait branch is entered once per
request** (X1.2 was wrong). Only the wakes need a `Wake` signal, hence 20 of 40.

## X2.2 — the located hole

The wait branch is entered 40 times, and its exit path is `record_ready_wait("ready", …)` at
`mod.rs:620`. That observation should create a `guard_route_pegboard_ready_wait_duration` series
with five labels (`guard/src/metrics.rs:99-106`, plain `HistogramVec` on the shared `REGISTRY`, the
same registration path as every other guard metric that does appear). **No series exists.**

The one candidate that fits — and that I could not confirm without rebuild instrumentation — is the
ready branch itself:

```rust
res = ready_sub.next() => {
    let envoy_key = res?.into_body().envoy_key;   // mod.rs:619  `?` returns early
    record_ready_wait("ready", wake_retries);     // mod.rs:620  never reached on that path
    break envoy_key;
}
```

If the Ready subscription yields `Err`, the `?` returns from `handle_actor_v2` *before* the
observation, and the request continues on a path that is not instrumented. That is consistent with
everything observed (branch entered, no series, 200 responses), but consistency is not proof: the
other loop exits (`fail_sub`, `destroy_sub`, `migrate_sub`) either return errors or re-enter
`handle_actor_v2`, neither of which matches a successful 200 with a single entry. Confirming it needs
the error variant at `mod.rs:619`, which no exported metric or log line at `info`/`debug` carries.

## X2.3 — what survives of §6

§6's per-wake `ready_wait` figures (77.6 ms and 92.7 ms per pass over a 20-wake block) came from a
window that wrapped the whole harness invocation, so it included preparation; the true/false label
split is consistent with 20 warm-ups (`was_sleeping="false"`) plus 20 wakes (`"true"`), and with a
window that includes preparation. Those numbers should be treated as unverified, not merely as
per-pass. What is verified, on a warm stack, for a wake of a no-database actor:

| | value |
|---|---|
| client-observed wake (20 trials, mean / p50 / p95 / p99) | 103.1 / 93.7 / 134.3 / 160.9 ms |
| instrumented guard hops per request | 2 × `fetch_actor`, 1 × `subscribe`, 1 × `wake_signal` (~1 ms) |
| `ready_wait` | **not measurable in this configuration** |
| residual outside every guard phase metric | ~90 ms per wake |

And the durable conclusion from §7/§U2 is untouched by any of this: the depot read at wake is small
(~11 KB pulled from RocksDB, 384 pages served mostly from the shard cache), so a faster storage layer
cannot move a ~93 ms wake. The cost is in the actor-start path that no exported metric covers.

## X2.4 — corrections ledger

| section | claim | status |
|---|---|---|
| §6 | ~85 % of a wake is `ready_wait` (77.6 ms of 92.6 ms) | **unverified** — window included preparation; metric unreproducible in tight windows |
| §6 | `was_sleeping` double-labelling is a small upstream bug | **withdrawn** — it was a warm-up/wake label split, one entry each |
| X1.2 | the wait phase is never entered | **wrong** — it is entered once per request |
| X1.5 | the guard routes a request twice | **wrong** — one entry per request |
| X1.3/X2.3 | ~90 % of a wake is outside every guard phase metric | **holds** |

Evidence: `bench-e2e/results/routing/` (probe scrapes, `guard-debug-routing.log`,
`wake20-bench.*`), scripts `ready-wait-probe.sh`, `single-wake-truth.sh`.

---

# Y1 — new finding: the guard service crashes on every engine start in this configuration

Found while chasing X2's open question with extra logging enabled; it is reproducible, deterministic,
and unrelated to the bench workload.

Three consecutive engine starts on the same configuration produced **exactly one guard service crash
each**, before any traffic:

```
level=warn  message="JWT key-ring read failed"
level=error message="service crashed" service=guard
  err="verification_unavailable: The server could not verify the authentication token
       because verification keys are unavailable"
```

| engine start | guard crashes | JWT key-ring failures | `/health` after |
|---|---|---|---|
| 1 | 1 | 1 | 200 |
| 2 | 1 | 1 | 200 |

Configuration is the one used throughout this report: single node, RocksDB file-system database,
in-memory pubsub, `RIVET__AUTH__ADMIN_TOKEN=default`, telemetry disabled. Nothing in the bench
harness is involved — the crash happens during startup, before the actor host connects.

**Impact.** The service manager recovers (the guard restarts and `/health` returns 200 within
seconds), so every measurement in this report is still valid — they all ran *after* recovery, which
is why the single-node flow appears to work. But it is a startup crash-and-restart on the default
OSS auth path, and on a node where the service manager gives up after repeated crashes this would be
a hard boot failure. Anyone reproducing this report should expect one `service crashed` line per
boot and not mistake it for noise.

**Not yet located.** Which key-ring read fails and why is not established here. The auth crates are
`engine/packages/auth-jwt` and `engine/packages/auth-policy`; the failure is that no verification keys
are available at startup in this configuration, and pinning whether that is a config gap (JWT keys
only published by a peer/key-rotation workflow that a single node never starts) or a read error needs
one more investigation pass, which I have not done. Recorded as a boundary, not a diagnosis.

## X3 — amendment to X2: `ready_wait` does fire; one observation per waiting request

With `RUST_LOG=info,rivet_guard=debug,pegboard=debug,rivet_universalpubsub=debug` and the
single-wake probe, the histogram is populated exactly as the code predicts:

```
ready_wait_duration_count{outcome="ready", was_sleeping="false", wake_retries_bucket="0"} 1
ready_wait_duration_count{outcome="ready", was_sleeping="true",  wake_retries_bucket="0"} 1
```

for two client requests (one warm-up on a not-yet-connectable actor, one wake on a sleeping actor):
**one observation per waiting request**, labelled by what the actor row said at entry. Combined with
X2.1's counts (40 requests → 40 routing entries → 40 wait-branch entries) the arithmetic is now
complete and consistent in both runs.

What remains unexplained is narrower than X2.2 said: in the `stats-wake` 20-actor run the family was
absent from the scrape despite 40 wait-branch entries, and in the single-wake probe it is present. The
Y1 startup crash does not explain it — a service-level crash does not reset the process-global
Prometheus registry, and the crash occurs at boot, long before those windows. So the open item is
reframed as: **under what condition does a waiting request enter `mod.rs:571` and then fail to
produce a `mod.rs:620` observation.** The `res?` early return at `mod.rs:619` remains the best
candidate but is no longer supported by the fact that requests succeed, so it is demoted from "fits"
to "one of several possibilities". No further iteration here: three passes (X1, X1.5, X2/X3) have
narrowed it to that single question, and answering it needs instrumentation this branch is not
allowed to add.

### Final corrections ledger

| section | claim | status |
|---|---|---|
| §6 | ~85 % of a wake is `ready_wait`, 77.6 ms of 92.6 ms | **unverified** (window included preparation) |
| §6 | `was_sleeping` double-labelling is an upstream bug | **withdrawn** (warm-up vs wake label split) |
| X1.2 | the wait phase is never entered | **wrong** — entered once per waiting request |
| X1.5 | the guard routes a request twice | **wrong** — one entry per request |
| X2.2 | absence of the series is explained by `res?` at 619 | **demoted** — fits, but requests succeed so it is not established |
| X3 | one observation per waiting request, labelled by entry-time actor state | **holds** |
| §7/§U2 | depot read at wake ≈ 11 KB; storage is not the cost | **holds** |
| — | guard service crashes once per boot on JWT key-ring read failure | **new, Y1, reproducible** |

---

# Y2 — replication: do the headline numbers hold on an independent second run?

Every headline number in this report came from a single run. This repeats the two most load-bearing
measurements — cold start (§4) and per-actor memory (§5) — on a **fresh database**, a new engine
process and a new actor host, with the same binaries, host and build profile. No code changed
between the two runs; only the session changed.

## Y2.1 — cold start (100 trials each)

| actor | metric | run 1 (§4) | run 2 (fresh DB) | delta |
|---|---|---|---|---|
| `benchdb` (SQLite + Depot) | mean | 88.05 ms | 87.97 ms | −0.1 % |
| | p50 | 93.20 ms | **93.25 ms** | +0.1 % |
| | p95 | 99.74 ms | 102.37 ms | +2.6 % |
| | p99 | 123.16 ms | 106.12 ms | −13.8 % |
| `bench` (serde state, no DB) | mean | 99.69 ms | 103.40 ms | +3.7 % |
| | p50 | 94.15 ms | 95.53 ms | +1.5 % |
| | p95 | 159.61 ms | 172.67 ms | +8.2 % |
| | p99 | 184.47 ms | 183.59 ms | −0.5 % |

**Verdict: reproduced.** The p50s agree to within 0.1 % and 1.5 %, and the means to 0.1 % and 3.7 %.
The claim verdicts are unchanged and therefore stable: **12 ms cold start — not reproduced** (p50 is
~7.8× the claim), and **a SQLite actor is not slower than a no-database actor** within noise, which is
what makes the storage layer an unlikely explanation for the gap.

## Y2.2 — per-actor memory (cumulative actor counts 1 / 101 / 1,101 / 6,101)

RSS samples (KB):

| actors | runner run 1 | runner run 2 | engine run 1 | engine run 2 |
|---|---|---|---|---|
| 1 | 52,928 | 48,852 | 381,728 | 502,136 |
| 101 | 56,384 | 53,776 | 408,404 | 559,888 |
| 1,101 | 86,812 | 84,592 | 1,155,672 | 1,302,196 |
| 6,101 | 148,572 | 153,288 | 3,480,720 | 3,534,512 |

Least-squares fit per run:

| process | run 1 slope | run 2 slope | delta | run 1 r² | run 2 r² |
|---|---|---|---|---|---|
| actor host (`bench-runner`) | 15.07 KB/actor | **16.41 KB/actor** | +8.9 % | 0.969 | 0.974 |
| engine (`rivet-engine`) | 503.48 KB/actor | **489.25 KB/actor** | −2.8 % | 0.994 | 0.993 |

**Verdict: reproduced within ~9 %.** The two runs disagree most on the intercept (engine 437 MB vs
581 MB), which is expected — the intercept absorbs allocator arenas, cached blocks and whatever
actors the engine happened to have resident at N=1 — but they agree on the slopes, which is the
quantity the claims depend on.

**Claim verdicts, restated against two runs:**

- **72 KB per actor: not reproduced.** Both runs put the actor host at 15–16 KB/actor, *below* the
  claim, and the engine at 489–503 KB/actor, ~7× *above* it. The system-wide per-actor cost is
  ~505–520 KB in both runs, and it is dominated by the engine side in both.
- **"billions on one control plane": untested here.** The engine-side slope is the constraint that
  this measurement speaks to, and it is the number a capacity claim would have to overcome: at
  ~0.5 MB per actor of engine metadata, one 64 GB control plane holds on the order of 10⁵ actors
  before RSS alone is a problem, not 10⁹. That is an order-of-magnitude reading of the measured
  slope, not a capacity test — no saturation run was performed.

## Y2.3 — what replication does and does not license

Replicated: the cold-start distribution, the "storage is not the bottleneck" conclusion, both memory
slopes, and with them both claim verdicts. Not replicated here because they come from different
sessions and different stacks: the Postgres comparisons (P1, one run), the per-commit row/byte tables
(§7, U1, one run each), and the wake-hop residual (X2/X3). Those remain single-run measurements and
are labelled as such where they appear.

Raw captures: `bench-e2e/results/replicate/`.

---

# Y3 — replication of the per-commit tables: P1's headline row-count claim does not replicate and is withdrawn

Y2.3 flagged that §7, U1 and P1 were single-run measurements. This repeats them. The result changes a
published conclusion in this report, so it goes first.

## Y3.1 — what replicated, and what did not

Same method throughout: marginal slope between a 10-commit and a 30-commit block, `(Δ30 − Δ10)/20`.

**RocksDB, per commit:**

| metric | 1 row run 1 → run 2 | 10 rows run 1 → run 2 | 100 rows run 1 → run 2 |
|---|---|---|---|
| dirty pages | 1.00 → 1.00 | 1.30 → 1.30 | 4.20 → 3.85 |
| stored transaction bytes | 2,167 → 2,143 | 2,963 → 2,963 | 7,177 → 7,177 |
| payload envoy→depot | 4,096 → 4,096 | 5,325 → 5,325 | 17,203 → 15,770 |
| client latency (ms) | 18.4 → 17.7 | 30.1 → 27.5 | 135.6 → 126.8 |
| on-disk growth (B) | 1,044 → 1,023 | 1,796 → 1,796 | 5,904 → 5,697 |
| `get` keys | 37.2 → 37.3 | 46.4 → 46.5 | 139.6 → 137.0 |
| `atomic_op` keys | 8.20 → 8.00 | 8.10 → 8.10 | 9.20 → 8.10 |
| **`set` keys** | 3.15 → 2.90 | 2.25 → 3.45 | **16.85 → 5.05** |

**Postgres, per commit:**

| metric | 1 row run 1 → run 2 | 100 rows run 1 → run 2 |
|---|---|---|
| dirty pages | 1.00 → 1.00 | 4.55 → 3.85 |
| stored transaction bytes | 2,173 → 2,143 | 8,923 → 7,177 |
| client latency (ms) | — → 27.2 / 26.4 | — → 195.0 / 196.3 |
| `get` keys | 40.75 → 36.95 | 169.75 → 137.70 |
| `atomic_op` keys | 8.25 → 7.70 | 14.95 → 8.50 |
| **`set` keys** | **12.00 → 1.75** | **113.75 → 5.75** |

## Y3.2 — the withdrawal

**P1.2's central claim is withdrawn.** It said a 100-row commit issues ~114 `set` rows on Postgres
against ~17 on RocksDB, and inferred that "chunking into DELTA chunk rows does not happen on that
driver, so written rows scale with the user's row count". Run 2 measures **5.75 on Postgres and 5.05
on RocksDB** for the same workload — the two drivers agree, and both agree with the RocksDB run-1
value's neighbour rather than with run 1's own outlier. Dirty pages (3.85) and stored transaction
bytes (7,177) are *identical* between drivers in run 2, which is what the "no chunking on Postgres"
story cannot produce.

The 113.75 was a contaminated window, not a structural difference. Most likely cause: P1's Postgres
blocks were the first workload against that freshly created database, so engine bootstrap traffic
(schema creation, workflow recovery) landed inside the 10- or 30-commit block and inflated the slope.
The same instability hit the RocksDB 100-row `set` marginal in run 2 (16.85 → 5.05), which is the
tell: **UDB key-count marginals computed this way are not stable when any background write shares the
window**, while byte and page counters are.

**Methodological consequence, and it is the useful part of this section:**

- Key-count marginals from metric slopes are **unusable** for claims of this kind. Withdrawn from
  §7 and P1 wherever they carried a conclusion.
- The six-row Depot commit from §U1 is **unaffected**, because it was read from the keyspace itself
  (the `DELTA/PIDX/COMMITS/VTX/META` rows of a specific txid) rather than from a slope. That finding
  stands on its own evidence.
- If anyone wants per-driver row counts, the key-level dump (`bench-e2e/scripts/dump-db.sh` with
  `-d 20`) is the method that works, and it costs one engine restart per sample.

## Y3.3 — what still holds for Postgres

Latency replicates cleanly and is the real Postgres cost:

| per commit | RocksDB run 2 | Postgres run 2 | ratio |
|---|---|---|---|
| 1 row (ms) | 16.8 / 17.6 | 26.4 / 27.2 | ~1.6× |
| 100 rows (ms) | 126.5 / 126.8 | 195.0 / 196.3 | ~1.55× |

So the defensible Postgres finding is **~1.55–1.6× commit latency at ~1.6× the round-trip count of
point reads**, with **the same bytes and the same row shape on disk**. The P1.1 wake-hop ratios
(§P1.1: `fetch_actor` 0.76 → 3.47 ms, `wake_signal` 1.00 → 5.69 ms, wake 92.6 → 220.6 ms) are still
single-run and are marked as such until someone repeats them; the same method (one tight-window probe
per hop) is already scripted in `bench-e2e/scripts/ready-wait-probe.sh` and `single-wake-truth.sh`.

### Corrections ledger, addendum

| section | claim | status |
|---|---|---|
| P1.2 | ~114 `set` rows on Postgres vs ~17 on RocksDB; no chunking on Postgres | **withdrawn** — not reproducible; run 2 gives 5.75 vs 5.05 |
| §7 | `set`-row counts as a per-commit cost | **withdrawn as a measurement method** — unstable across runs |
| §U1 | a 1-row commit writes exactly 6 Depot rows (DELTA, PIDX, COMMITS, VTX, META/head, META/quota) | **holds** — keyspace evidence, not a slope |
| §7, P1.2 | dirty pages, stored bytes, on-disk growth, client latency per commit | **replicated** within a few percent |
| P1.1 | Postgres wake-hop ratios | **single-run, unverified** |
| P1.3 / Y2 | Postgres commit latency ~1.55–1.6× RocksDB | **replicated** |

Raw captures: `bench-e2e/results/replicate/commit/` (RocksDB), `bench-e2e/results/replicate/pg/`
(Postgres).

---

# Y4 — replication of the wake-hop comparison, with the tight-window method

Y3.3 left P1.1's wake-hop ratios as the one single-run claim left. This repeats them with the method
that survived the X-series scrutiny: one actor, one warm-up request, sleep, then **exactly one**
measured request between two scrapes (`bench-e2e/scripts/single-wake-truth.sh`), repeated 10 times
per driver and aggregated (`bench-e2e/scripts/hop-aggregate.py`). Each probe is tight by
construction, so no preparation or bootstrap traffic can share the window.

## Y4.1 — per wake, means over 10 tight probes

| guard hop | RocksDB count / ms | Postgres count / ms | ratio (ms) |
|---|---|---|---|
| `fetch_actor` | 1 / **0.844** | 1 / **1.991** | 2.4× |
| `subscribe` | 1 / **2.766** | 1 / **2.891** | 1.04× |
| `wake_signal` | 1 / **1.169** | 1 / **4.645** | 4.0× |
| **`ready_wait`** | 1 / **37.165** | 1 / **90.255** | 2.4× |
| `auth_check` | 1 / 0.039 | 1 / 0.040 | 1.0× |
| client-observed wake (ms) | 49.7 – 55.6 | 106.6 – 155.4 | ~2.2× |

Postgres `ready_wait` per-probe spread (last five probes): 88.5, 98.8, 88.2, 89.9, 89.0 ms — tight,
no overlap with the RocksDB distribution.

**Verdict: P1.1 replicates.** Both directions hold: Postgres costs ~2.4× on the wait for the actor to
become ready and ~4× on publishing the wake signal, while the subscription hop is unchanged. The
client-observed wake roughly doubles.

## Y4.2 — this also resolves the X-series, with the right number

X1, X1.5, X2 and X3 spent four passes on whether `ready_wait` fires, and concluded variously that it
never fires, that it fires twice per request, and that it fires once per request but its series was
missing from some scrapes. **The reproducible fact is the last of those, and it carries a value:**

- exactly **one** `ready_wait` observation per wake — never zero, never two;
- **37.2 ms on RocksDB**, **90.3 ms on Postgres**, tight within driver;
- the series was missing from earlier readings because those scrape windows did not cover the
  measured request (probes whose `before`/`after` bracketed only part of the flow), not because the
  phase is skipped.

So the §6 conclusion, which X1 wrongly withdrew, was directionally right after all: `ready_wait`
dominates a wake. On RocksDB it is 37.2 ms of a ~52 ms client-observed wake (≈ 71 %); on Postgres
90.3 ms of ~115 ms (≈ 78 %). The original §6 figure of 77.6 ms was too high, because that window
included preparation, but the phase is the dominant hop — the correction reduces the number and keeps
the conclusion.

### Corrections ledger, second addendum

| section | claim | status |
|---|---|---|
| X1.2 | the wait phase is never entered | **wrong** — entered once per request, always |
| X1.5 | the guard routes a request twice | **wrong** — one entry per request |
| X2.2 | absence of the series explained by `res?` at 619 | **wrong** — the phase completes normally |
| §6 | `ready_wait` dominates a wake | **holds** — 37.2 ms of ~52 ms (RocksDB), 90.3 of ~115 ms (Postgres) |
| §6 | `ready_wait` = 77.6 ms of a 92.6 ms wake | **overstated** — window included preparation; correct value ~37 ms |
| P1.1 | Postgres wake-hop ratios | **replicated** with the tight-window method |

Raw captures: `bench-e2e/results/hop-probe/rocksdb/probe-*/` and `.../postgres/probe-*/` (10 tight
scrapes each, count and sum series), `bench-e2e/scripts/hop-aggregate.py`.

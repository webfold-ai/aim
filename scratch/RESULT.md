# udb-chaos — fault injection and crash recovery for UniversalDB drivers

Branch `sang/faultchaos`, base `a247981` (rivet pinned). Everything in this
document was measured on the remote box; nothing was built on the laptop.

## What was built

A new fork-owned workspace member, `engine/packages/udb-chaos` (added to the
root `Cargo.toml` member list — the only change outside the new directory):

| path | what |
|---|---|
| `src/lib.rs` | crate root |
| `src/toxic_proxy.rs` | TCP toxic proxy: latency, bandwidth, `reset_peer`, `timeout` |
| `src/workload.rs` | the correctness workload (counter + multi-key batch) and every invariant check |
| `src/results.rs` | the sangdb-bench JSON schema the numbers are written in |
| `src/bin/udb_chaos_pg.rs` | Part A — network-fault matrix against the Postgres driver; also runs the embedded drivers for the baseline and the `rmw` lost-update comparison |
| `src/bin/udb_chaos_crash.rs` | Part B parent: spawn, `SIGKILL`, reopen, verify, torn-WAL cases |
| `src/bin/udb_chaos_crash_child.rs` | Part B child: commit loop + fsync'd ack log |

The drivers themselves are never modified. Part A points the Postgres driver at
the proxy's address and the proxy at the container; Part B talks to a directory
and `--driver` picks which embedded driver opens it.

## Manifest

| | |
|---|---|
| host | `nervous-system-twn`, Linux 6.8.0-136-generic x86_64, 71 GB RAM |
| cpu | AMD Ryzen 7 5700X, 8 cores visible; `scaling_governor` not exposed on this host |
| rustc / cargo | 1.97.0 (2d8144b78 2026-07-07) / 1.97.0 (c980f4866 2026-06-30) |
| build profile | **DEBUG** (`CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_BUILD_JOBS=4`, shared `CARGO_TARGET_DIR=/root/rivet-p0/target`) |
| postgres | container `test-postgres-faultchaos-0001`, image `postgres:18`, host port 15432, started and owned by this task |
| rocksdb | crate `rocksdb 0.24.0`, `RocksDbDatabaseDriver`, default `Options` |
| sangstore | driver merged from `/root/rivet-sangstore` branch `sang/sangstore`, tip `a409a9e` (includes the verified fix commit `c5c8154`), `StoreOptions::default()` → `sync_on_commit: false` |
| seeds | every run: `--seed 20260928` |
| date | 2026-10-04 UTC |

**These are DEBUG builds.** The latency percentiles are a correctness signal —
how much a toxic adds to a commit — and are not comparable to Rivet's published
numbers or to any release measurement.

## Headline results

1. **Under `reset_peer` 5% the Postgres driver applied 365 increments for 160
   acknowledged commits.** Every one of those commits was acknowledged `Ok`;
   205 applications were duplicates. The driver's `maybe_committed` is dead
   code (`is_maybe_committed()` returns `false` unconditionally) and the
   single-node commit path sets `dedup_key: None`, so nothing dedups a resend
   across a reset.
2. **Read-modify-write loses updates on all three drivers, and the cause is
   located and is *not* a bug in any of them**: a read registers a conflict
   range only under `Serializable` (`tx_ops.rs:231-235`), so under `Snapshot` a
   read-modify-write cannot conflict by construction. Changing only the
   isolation level: Postgres 49/160 → **160/160**, SangStore 40/160 →
   **160/160**, RocksDB 12 of 15 runs lost updates (counters 137–160) → **7/7
   exact**. An earlier note calling RocksDB's loss "unexplained" was wrong; it
   is the same rule, and the two exact RocksDB runs were the outliers.
3. **Crash recovery is clean on both embedded drivers.** 130 random-window
   SIGKILLs (90 RocksDB, 40 SangStore) plus 80 kills aimed at the mid-commit
   window: zero lost acks, zero partial batches, zero counter regressions, zero
   open failures, across 210 kills in total.
4. **RocksDB loses a read-modify-write update under real contention even at
   `Serializable`**, where the conflict machinery is supposed to prevent it: 6
   of 13 runs lost exactly one of 400 increments, silently, with the driver's
   own retry limit in force. SangStore, sharing the same conflict tracker, lost
   none in 13 runs. The mechanism is **not located** and is written up as a
   quantified defect, not a diagnosis.
5. **But a torn WAL tail can lose an *acknowledged* commit**, and the no-fsync
   default is why: in the SangStore mid-commit run the tail-truncated and
   bit-flipped copies each recovered to 58 of 59 commits, and the dropped record
   was one the harness had acknowledged. Under `SIGKILL` alone — no torn
   tail — zero acknowledged commits were lost in 210 kills. An ack from a
   `sync_on_commit: false` store promises the bytes reached the OS, not that they
   survive a torn write.

## Exact commands

```sh
export SSH_AUTH_SOCK=/run/user/1000/gcr/ssh
ssh root@10.0.63.45 'source /root/rivet-work/ENV.sh && cd /root/rivet-faultchaos && cargo build -p udb-chaos --bins'
git fetch /root/rivet-sangstore sang/sangstore && git merge --no-edit FETCH_HEAD
```

Postgres container (started and owned by this task; the name follows the
`rivet_test_deps_docker` convention):

```sh
docker run -d --name test-postgres-faultchaos-0001 \
  -e POSTGRES_PASSWORD=chaos -e POSTGRES_USER=chaos -e POSTGRES_DB=chaos \
  -p 15432:5432 postgres:18
```

Part A, atomic-add counter, scenarios 1–7 (log `logs/fc-parta2.log`):

```sh
/root/rivet-p0/target/debug/udb-chaos-pg \
  --pg-url "postgres://chaos:chaos@127.0.0.1:15432/chaos?sslmode=disable" \
  --counter-mode atomic-add --prefix run1 --tasks 4 --ops 40 --seed 20260928 \
  --out results/udb-chaos/part-a
```

Part A, the reset/timeout scenarios, rerun after the harness fix (log
`logs/fc-parta3.log`):

```sh
for s in reset-peer-5pct reset-peer-20pct timeout-idle-2000ms; do
  /root/rivet-p0/target/debug/udb-chaos-pg \
    --pg-url "postgres://chaos:chaos@127.0.0.1:15432/chaos?sslmode=disable" \
    --counter-mode atomic-add --prefix run1 --tasks 4 --ops 40 --seed 20260928 \
    --only $s --out results/udb-chaos/part-a-reset
done
```

Part A, read-modify-write counter, first full run (log `logs/fc-parta.log`):

```sh
/root/rivet-p0/target/debug/udb-chaos-pg \
  --pg-url "postgres://chaos:chaos@127.0.0.1:15432/chaos?sslmode=disable" \
  --prefix run1 --tasks 4 --ops 40 --seed 20260928 --out results/udb-chaos/part-a
```

Counter-mode comparison, fresh key namespaces, control toxic, no faults:

```sh
for mode in rmw atomic-add; do
  /root/rivet-p0/target/debug/udb-chaos-pg --counter-mode $mode --prefix diag3 \
    --tasks 4 --ops 40 --only control --seed 20260928 \
    --pg-url "postgres://chaos:chaos@127.0.0.1:15432/chaos?sslmode=disable" \
    --out results/udb-chaos/diag3-pg-$mode
  /root/rivet-p0/target/debug/udb-chaos-pg --driver rocksdb \
    --pg-url "postgres://u@127.0.0.1:1/u" --db /root/rivet-work/fc-d3-rocksdb-$mode \
    --counter-mode $mode --prefix diag3 --tasks 4 --ops 40 --only control --seed 20260928 \
    --out results/udb-chaos/diag3-rocksdb-$mode
  /root/rivet-p0/target/debug/udb-chaos-pg --driver sangstore \
    --pg-url "postgres://u@127.0.0.1:1/u" --db /root/rivet-work/fc-ss-rmw-$mode \
    --counter-mode $mode --prefix sang1 --tasks 4 --ops 40 --only control --seed 20260928 \
    --out results/udb-chaos/diag-sangstore-$mode
done
```

Part B:

```sh
# RocksDB (log logs/fc-partb.log)
/root/rivet-p0/target/debug/udb-chaos-crash --driver rocksdb \
  --iterations 60 --min-kill-ms 20 --max-kill-ms 900 --max-commits 2000 \
  --seed 20260928 --db /root/rivet-work/fc-partb-db \
  --work /root/rivet-work/fc-partb-run --out results/udb-chaos/part-b

# SangStore (log logs/fc-partb-sangstore.log)
/root/rivet-p0/target/debug/udb-chaos-crash --driver sangstore --wal-file wal.log \
  --iterations 30 --min-kill-ms 20 --max-kill-ms 900 --max-commits 2000 \
  --seed 20260928 --db /root/rivet-work/fc-ss-db \
  --work /root/rivet-work/fc-ss-run --out results/udb-chaos/part-b-sangstore
```

Mid-commit targeted kills (see the section of that name below):

```sh
for driver in sangstore rocksdb; do
  /root/rivet-p0/target/debug/udb-chaos-crash --driver $driver --wal-file wal.log \
    --batch-keys 256 --kill-on-phase txn_open --iterations 40 \
    --min-kill-ms 200 --max-kill-ms 800 --max-commits 2000 --seed 20260928 \
    --db /root/rivet-work/fc-<driver>3-db --work /root/rivet-work/fc-<driver>3-run \
    --out results/udb-chaos/part-b-<driver>-midcommit
done
```

## faultbox: it does not build on this box

`faultbox` was rsynced to `/root/rivet-faultchaos-faultbox` and built there. It
does not build, for two independent reasons, recorded verbatim.

**(1) Its workspace manifests do not resolve on this host.** The path
dependencies point outside the checkout, at a directory that does not exist here:

```
$ cargo build --release -p faultbox-cli -p faultbox-chaosmonkey
error: failed to load manifest for workspace member `/root/rivet-faultchaos-faultbox/crates/faultbox-core`
referenced by workspace at `/root/rivet-faultchaos-faultbox/Cargo.toml`

Caused by:
  failed to load manifest for dependency `faultbox-auth`

Caused by:
  failed to load manifest for dependency `hashtrinity`

Caused by:
  failed to read `/root/fold-memory/hashtrinity/Cargo.toml`

Caused by:
  No such file or directory (os error 2)
```

(`crates/faultbox-core/Cargo.toml` and `crates/faultbox-cli/Cargo.toml` both
declare `hashtrinity = { path = "../../../fold-memory/hashtrinity" }`, which
resolves to `/root/fold-memory/hashtrinity` from that checkout.)

**(2) Its `transport` dependency is unfetchable here**, because this host has no
credentials for that private repository. Nothing on the host's network was
changed to work around this, per the task rules:

```
$ git ls-remote https://github.com/Ptyktos/transport.git v0.1.0
fatal: could not read Username for 'https://github.com': No such device or address
```

**Stand-in.** `src/toxic_proxy.rs` is a tokio TCP toxic proxy covering exactly
the toxics Part A needs (latency with jitter, bandwidth, `reset_peer`,
`timeout`), with toxics swappable at runtime. Differences from
`faultbox-core`/toxiproxy, stated so the numbers are not read as more than they
are:

* **latency** delays the first chunk in each direction, once per connection, so
  one request/response round trip pays it twice. Toxiproxy delays every chunk,
  which on the Postgres wire protocol would multiply the delay by the chunk
  count per query.
* **`reset_peer`** arms `SO_LINGER = 0` on the socket (through a `try_clone`
  handle) before the close, so the kernel emits RST rather than FIN. The
  per-connection RNG is seeded from the toxic's recorded seed plus a random
  component, so an individual reset is not byte-reproducible; the configuration
  is.
* **`timeout`** closes an idle connection gracefully (FIN); toxiproxy's is also
  a close, not a reset.
* **bandwidth** sleeps `chunk_len / bytes_per_sec` per 8 KiB chunk.
* No REST control plane: the harness holds the proxy in-process and swaps
  toxics directly, which is all Part A needs.

## Part A — network faults on the Postgres driver

### Workload and invariants

4 concurrent tasks × 40 logical commits = 160 per scenario. One logical commit
is one transaction through `Database::txn` (the production entry point, so the
driver's own retry loop, its `maybe_committed` handling and its Postgres commit
path are all in the loop) that

1. increments one shared counter key, and
2. writes 4 keys (`BATCH_KEYS`) that are only meaningful together.

The closure checks `RetryableTransaction::maybe_committed()` on entry and skips
re-applying if it is set, recording the commit id so the lost-ack check after
the fact can tell an honest ack from a lost one.

Invariants checked after each scenario, on a store that is no longer being
broken (toxics removed first, then reads through the same live database handle):

1. final counter == number of commits that returned `Ok` (no lost ack, no
   double apply, no lost update);
2. for every commit id in `0..tasks*ops`: its 4 batch keys are all present with
   that id as the token, or all absent — never a subset, never mixed tokens;
3. every id that was acknowledged is present;
4. every id whose commit failed is *not* applied (a phantom apply is a
   violation, not a rounding error).

### Located boundary: the counter loss is `Snapshot` semantics, not a broken tracker

The conflict tracker is correct. `TransactionConflictTracker::check_and_insert`
(`engine/packages/universaldb/src/conflict_tracker.rs:70-150`) implements
FoundationDB's directional rule properly: a transaction's **reads** are checked
against retained **write** ranges from transactions that committed inside its
version window, and blind write-vs-write explicitly does not conflict. Reading
the code that feeds it locates the boundary exactly:

```rust
// engine/packages/universaldb/src/tx_ops.rs:231-235  (Operations::get)
pub fn get(&self, key: &[u8], isolation_level: IsolationLevel) -> GetOutput {
    if let IsolationLevel::Serializable = isolation_level {
        self.add_conflict_range(key, &end_of_key_range(key), ConflictRangeType::Read);
    }
```

A read at `IsolationLevel::Snapshot` registers **no** read conflict range. A
read-modify-write therefore has no read set to be aborted on, and under FDB's
correct directional rule its blind write-vs-write against a concurrent writer
is *not* a conflict. The lost update is the specified behaviour of the
isolation level, not a defect in the tracker, the resolver or the store.

This harness read at `Snapshot` (the natural default), which is why the first
full run failed invariant 1 on every scenario. Switching **only** the read
isolation level, with the identical workload, seed and driver:

| driver | counter mode | reads at | acked | logical retries | final counter | invariant 1 |
|---|---|---|---:|---:|---:|---|
| Postgres | read-modify-write | Snapshot | 160 | 0 | **49** | violated |
| Postgres | read-modify-write | **Serializable** | 160 | 0 | **160** | **held** |
| SangStore | read-modify-write | Snapshot | 160 | 0 | **40** | violated |
| SangStore | read-modify-write | **Serializable** | 160 | 0 | **160** | **held** |
| RocksDB | read-modify-write | Snapshot | 160 | 0 | 146 (12 of 15 runs lost updates; range 137–160) | violated |
| RocksDB | read-modify-write | Serializable | 160 | 0 | **160** (7 of 7 runs) | **held** |

Artifacts `results/udb-chaos/iso-{pg,sangstore,rocksdb}-rmw-{snapshot,serializable}/`.

**Correction to an earlier statement.** The previous commit of this report
called the SangStore read-modify-write row "a SangStore regression". It is not
SangStore-specific and it is not a regression: SangStore behaves exactly like
Postgres because both inherit the same `tx_ops::Operations::get` rule, and both
are exact at `Serializable`. There is no SangStore defect in this measurement.

`logical_retries` is 0 even in the `Serializable` rows, which is expected and
not evidence of "no conflicts happened": a conflict is absorbed by the driver's
internal retry loop, which re-runs the closure and still returns one `Ok` to
the caller. The harness counts only logical commits it had to re-run itself.

**Closing the open question.** An earlier revision of this report flagged
RocksDB as anomalous: exact at `Snapshot` on two re-runs, but 3 lost updates in
an earlier one, and offered no explanation. Repeating the identical
configuration settles it — the two exact runs were the outliers.

| configuration | runs | exact (counter = 160) | runs that lost updates | counter range |
|---|---:|---:|---:|---|
| RocksDB, read-modify-write, `Snapshot` | 15 | 3 | **12** | 137–160 |
| RocksDB, read-modify-write, `Serializable` | 7 | **7** | 0 | 160 |

The 12 consecutive repeats (`--prefix rep1..rep12`, fresh directory each, same
seed) lost updates in 11 of 12. So all three drivers behave the same way under
each isolation level, and the located boundary above explains all of them. No
open question remains in this report.

Artifacts: `results/udb-chaos/iso-repeat/rocksdb-rmw-snapshot-repeat.json`,
`results/udb-chaos/iso-repeat/rocksdb-rmw-serializable-repeat.json`.

### First: the counter mode has to be pinned down

The first full run failed the counter invariant on *every* scenario including
the no-toxic control. That was not a network result. With fresh key namespaces
and no faults at all (`--prefix diag3 --counter-mode … --tasks 4 --ops 40
--only control --seed 20260928`):

| driver | counter mode | acked | final counter | invariant 1 |
|---|---|---|---|---|
| Postgres | `atomic_add` (`MutationType::Add`) | 160 | **160** | holds |
| Postgres | read-modify-write | 160 | **51** | violated — 109 lost updates |
| SangStore | `atomic_add` | 160 | **160** | holds |
| SangStore | read-modify-write | 160 | **41** | violated — 119 lost updates |
| RocksDB | `atomic_add` | 160 | **160** | holds |
| RocksDB | read-modify-write | 160 | **157** | violated — 3 lost updates |

A repeat of the RocksDB read-modify-write row gave 160/160, so its loss is
non-deterministic; Postgres and SangStore reproduce at 51 and 41. In every
read-modify-write run the reported **logical retry count is 0** while up to 119
of 160 updates vanish: the driver never reports the conflict at all.

Read this as: with `Snapshot` reads, a read-modify-write loses updates on
Postgres and SangStore by construction (see the located boundary above — the
cause is `tx_ops.rs:231-235`, and `Serializable` reads make both exact). The
atomic-add row is the control proving the storage and the batch keys are fine.
This is the same lost-update symptom udbbench reported; the two observations
were made independently, in different processes, on different stores, and they
agree.

The SangStore read-modify-write row was reported to the coordinator as a
SangStore failure and **that attribution was wrong** — see the located boundary
above. Replayed per instruction (seed `20260928`, namespace `sang1`, driver
`sangstore`, 4 tasks × 40 ops, `--only control`, failing assertion invariant 1
`counter is 41 but 160 commits were acknowledged`) it reproduces exactly, and
it disappears at `--read-isolation serializable`. Nothing in SangStore needs
fixing for it; the behaviour comes from the shared `tx_ops` read-range rule.

Because of this the Part A matrix is run in `atomic-add` mode, which makes the
counter an exact witness of exactly-once commit behaviour instead of burying
the network result under a known defect.

### Results — atomic-add counter, no fault beyond the named toxic

`conns` is how many TCP connections the proxy accepted during that scenario —
the cheapest evidence that a toxic fired on the wire. Rows 1–7 come from
`logs/fc-parta2.log`, rows 8–10 from the rerun `logs/fc-parta3.log`.

| scenario | acked | failed | logical retries | p50 ms | p99 ms | max ms | conns | final counter | invariants |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| control | 160 | 0 | 0 | 5.70 | 71.91 | 112.12 | 5 | 160 | **held** |
| latency 50 ms | 160 | 0 | 0 | 5.59 | 177.96 | 177.97 | 6 | 160 | **held** |
| latency 50 ms + jitter 20 ms | 160 | 0 | 0 | 5.66 | 229.00 | 231.90 | 6 | 160 | **held** |
| latency 200 ms | 160 | 0 | 0 | 5.83 | 476.39 | 476.41 | 6 | 160 | **held** |
| latency 200 ms + jitter 50 ms | 160 | 0 | 0 | 5.59 | 545.00 | 547.89 | 6 | 160 | **held** |
| bandwidth 64 KiB/s | 160 | 0 | 0 | 130.93 | 224.93 | 289.98 | 7 | 160 | **held** |
| bandwidth 16 KiB/s | 160 | 0 | 0 | 361.61 | 593.87 | 593.91 | 7 | 160 | **held** |
| reset_peer 5% | 160 | 0 | 96 | 13419.57 | 138848.89 | 147679.90 | 904 | **365** | **VIOLATED** |
| reset_peer 20% | 4 | 156 | 794 | 2.77 | 229850.51 | 509519.30 | 6365 | 4 | held |
| timeout idle 2000 ms | 160 | 0 | 0 | 6.00 | 111.92 | 114.90 | 6 | 160 | held |

`maybe_committed` was observed **0** times in every scenario. Lost acks, phantom
applies and partial batches were 0 in every row.

Reading the table:

* **Latency and bandwidth are handled cleanly.** p99 tracks the injected delay
  (≈2× the configured latency, as the stand-in delays both directions) and every
  invariant holds. No retries were needed: the driver's own retry loop was never
  entered.
* **`reset_peer` 5% is a correctness failure, not a performance one.** 160 of
  160 commits were acknowledged and 96 logical retries happened, yet the counter
  reached **365** — 205 applications of commits that were already durable. The
  driver applied a commit, lost the reply to the reset, reported a retryable
  error, and re-applied. Nothing stopped it: `maybe_committed` is never set and
  the single-node commit path passes `dedup_key: None`
  (`engine/packages/universaldb/src/driver/postgres/commit.rs`, `submit_local`),
  so there is no dedup in this configuration at all. The multi-node NATS path
  does carry a dedup key; it was not exercised here.
* **`reset_peer` 20% is a liveness failure only.** 156 of 160 commits exhausted
  the retry budget (5 logical retries each) and returned `Err`; the counter and
  the batches are exactly consistent with the 4 acknowledged commits. So the
  driver does not lie once it gives up — the damage at 5% is silent double
  application, not a wrong failure report.
* **`timeout idle 2000 ms` is effectively a control row.** The Postgres pool
  never idles 2 s under this workload, so the toxic almost never fires
  (p99 111.92 ms). It is reported for completeness, not as a result about the
  driver.

### The one defect that survives `Serializable`: RocksDB loses an update under real contention

Everything above says the conflict machinery is correct. Pushing it harder
shows one place where it is not. The harness gained `--retry-limit`, which
hands the driver `Transaction::retry_limit(n)`: at `0` the driver surfaces the
first conflict instead of absorbing it, so conflicts can be **counted** rather
than inferred. The configuration is 8 concurrent tasks × 50 read-modify-writes
on one counter at `Serializable` — so conflicts are real and frequent (~5% of
commits, 16–24 per 400 on both embedded drivers) — and every invariant is
checked after every run.

| configuration | runs | runs that lost an update | update lost per bad run | conflicts per run | other violations |
|---|---:|---:|---:|---:|---:|
| RocksDB, `Serializable`, `--retry-limit 0` | 7 | **3** | exactly 1 | 20–24 | none |
| RocksDB, `Serializable`, driver's own retry limit | 6 | **3** | exactly 1 | absorbed internally (p99 64–147 ms) | none |
| SangStore, `Serializable`, `--retry-limit 0` | 7 | 0 | — | 16–17 | none |
| SangStore, `Serializable`, driver's own retry limit | 6 | 0 | — | absorbed internally (p99 25–65 ms) | none |

What the bad runs look like: `final_counter = 399` against `acked = 400`, with
**zero** lost acks, **zero** phantom applies and **zero** partial batches. The
four batch keys of every acknowledged commit are present; one counter increment
simply never landed. It is a silent lost update, not a reported failure, and
the driver's own retry loop does not prevent it — it happens with the retry
limit at its normal value, which is the configuration an application runs in.

Frequency is about **1 update in 400 commits** at 8-way concurrency: 6 of 13
RocksDB runs, none of 13 SangStore runs, across both retry settings.

**Not located.** Four experiments narrow it and none of them explain it, so this
report claims no mechanism.

1. *Not the store.* Giving each of the 8 tasks its own counter — same code, same
   concurrency, zero shared-key contention — RocksDB was exact in **8 of 8**
   runs, every shard landing exactly on its 50 acknowledged commits
   (`--counter-shards 8`). The loss needs a shared key being read-modify-written.
2. *Not a mishandled conflict — a missed one.* With the tracker at debug
   (`RUST_LOG=universaldb::conflict_tracker=debug`), four consecutive runs
   detected 19, 19, 20 and 21 conflicts and **all four still lost one update**.
   So detection is working and firing regularly; roughly one real conflict in
   400 commits never reaches `check_and_insert`'s scan at all.
3. *Not the tracker.* `conflict_tracker.rs:70-150` is correct and is shared by
   both drivers, and SangStore does not lose updates.
4. *Not the commit ordering.* `transaction_task.rs:371-379` checks conflicts
   before `txn.commit()`, under the tracker's mutex, so two commits cannot pass
   each other.

One candidate was raised and killed by evidence: `RocksDbTransactionDriver::reset()`
(`transaction.rs:278-283`) re-assigns `start_version` without rebuilding the
task's snapshot, which would let a transaction read a stale snapshot while
claiming a start version newer than a concurrent commit — exactly a missed
conflict. `grep -rn "\.reset()" engine/packages/universaldb/src/` returns
nothing: `reset()` is never called, so that path cannot be the cause.

What is left is the interaction between the eagerly-assigned `start_version`
(`transaction.rs:63`) and the lazily-created transaction snapshot in
`ensure_transaction()`, which is created on the first operation rather than at
version assignment. That is the next thing to instrument, and it is a
hypothesis about where to look — not a finding.

Supporting runs and artifacts:
`results/udb-chaos/contention-repeat-counts.json` (the repeat table above),
and the per-run shards from the un-contended control are visible in each run's
`chaos.invariants.per_shard_counters`.

Reproduce:

```sh
udb-chaos-pg --driver rocksdb --db <fresh dir> --prefix confrl \
  --counter-mode rmw --read-isolation serializable --tasks 8 --ops 50 \
  --only control --seed 20260928
# expect final_counter 399 in roughly half of runs, with no other violation
```

### Read-modify-write run (first full pass, log `logs/fc-parta.log`)

Same matrix with the counter written as read-modify-write. Every row failed
invariant 1 for the reason in the table above — the counter never matched the
acked count even at the control — so those counter values are not evidence
about the network. What the run does add is the retry and failure counts under
each toxic: `reset_peer` 5% → 159 acked / 1 failed / 141 logical retries;
`reset_peer` 20% → 8 acked / 152 failed / 781 retries; and it recorded **one
phantom apply** at 20% — a commit that returned `Err` and was nonetheless
present in the store, which is the same missing-dedup gap seen from the other
side.

## Part B — SIGKILL crash recovery

### Process crash vs power loss

Neither RocksDB's default `WriteOptions` nor SangStore's default
`StoreOptions` (`sync_on_commit: false`, documented as matching
`WriteOptions::default()`) fsyncs on commit, so an acknowledged write can
legitimately be lost to a **power cut**: the ack says "the driver handed it to
the OS", not "the bytes are on the platter". A **`SIGKILL` is not a power cut**
— the kernel keeps the pages the dead process wrote; only the process's own
unsynced state is lost. So under SIGKILL an acknowledged commit that is missing
afterwards is a real defect, and that is the case tested. **The power-loss case
is not tested** and nothing here says anything about it.

### Method

Each iteration: the parent starts `udb-chaos-crash-child` against a directory,
waits until the child is inside its commit loop, sleeps a random 20–900 ms
(seeded), reads the child's phase marker, sends `SIGKILL`, waits, then reopens
the database with the same driver and checks everything below. The child appends
every acknowledged commit id to a **separate file** which is `fsync`'d on every
append, so an id in that log is a durable promise the store must be able to
honour.

Checks per iteration: the database opens; every id in the ack log is present;
no id below the counter has a partially applied or mixed batch; the counter
never goes backwards across reopens; and the count of applied-but-unacked
commits is reported rather than assumed to be zero.

Phase markers: `txn_open` (a commit is in flight — this is the mid-batch kill),
`post_commit_pre_log` (durable, not yet acknowledged), `logged`.

### Results

| | RocksDB | SangStore |
|---|---:|---:|
| iterations / kills | 60 | 30 |
| database open failures | 0 | 0 |
| commits applied | 2690 | 1388 |
| acknowledged in the log | 2679 | 1378 |
| applied but unacknowledged | 325 | 116 |
| **lost acks** | **0** | **0** |
| **partially applied batches** | **0** | **0** |
| **mixed-token batches** | **0** | **0** |
| **counter regressions** | **0** | **0** |
| **invariant violations** | **0** | **0** |

Kill phase histogram — where the signal landed:

| phase | RocksDB | SangStore |
|---|---:|---:|
| `logged` (between commits) | 33 | 19 |
| `post_commit_pre_log` (durable, unacknowledged) | 23 | 11 |
| `txn_open` (commit in flight, mid-batch) | 4 | 0 |

"Applied but unacknowledged" is the expected consequence of killing in
`post_commit_pre_log`: the commit is durable, the ack was not yet fsync'd. It is
counted, not asserted against.

Torn-write cases, on **copies** of the closed database so the primary is
untouched:

| case | driver | mutation | opened | recovered counter | acked present | prefix intact |
|---|---|---|---|---:|---|---|
| `wal-tail-truncated` | RocksDB | last 32 bytes of the newest `*.log` removed | yes | 2690 (= applied) | all | yes |
| `wal-last-byte-flipped` | RocksDB | low bit of the last byte flipped | yes | 2690 (= applied) | all | yes |
| `wal-tail-truncated` | SangStore `wal.log` | last 32 bytes removed | yes | **1387** of 1388 | all 1378 | yes |
| `wal-last-byte-flipped` | SangStore `wal.log` | low bit of the last byte flipped | yes | **1387** of 1388 | all 1378 | yes |

SangStore logged `truncated a torn write-ahead tail on open … kept=377264
dropped=240` (and `dropped=272` for the bit flip) and reopened. Recovering to
1387 of 1388 with every acknowledged commit present and every id below the
counter fully applied is the required behaviour: a torn tail may lose the last
in-flight record, and it lost only an unacknowledged one. RocksDB, whose
recovery is WAL-replay based, lost nothing here.

### Closing the mid-commit gap (targeted kills)

The two SangStore runs above and the RocksDB run contain almost **no**
mid-commit kills: 0 in 30, 0 in 60 and 4 in 60. That is not luck, it is a
measurement blind spot — with the default 4-key batch the commit itself takes
~0.24 ms out of a ~6.6 ms loop, so a uniformly random kill lands inside it with
probability ~3%, and the property Part B most exists to test ("no partially
applied batch") was barely exercised.

So the harness gained two switches, both additive:

* `--batch-keys N` — widens the write set, which makes the commit itself take
  proportionally longer, so the mid-commit window is genuinely wide rather than
  a rounding error;
* `--kill-on-phase txn_open` — polls the child's phase marker every 200 µs and
  signals the instant it reaches that phase, with the random-delay window kept
  as a deadline so an iteration can never hang. Measured phase-miss count is
  reported.

`WorkloadConfig` grew a `batch_keys` field defaulting to `BATCH_KEYS = 4`, so
Part A's behaviour and its numbers are unchanged.

**A bug in this change, caught and corrected.** Making the batch size
configurable initially produced `n if … => { batch_keys => …, present => … }`
in `workload::batch_state`, where the bare `batch_keys =>` arm *binds* rather
than compares: every non-zero key count took that arm, so a batch with, say, 100
of 256 keys present and all matching tokens would have been reported `Applied`
instead of `Partial`. rustc flagged it as an unreachable pattern. The two runs
above were **redone from scratch** after the fix (the first pair of mid-commit
runs is not reported, because its checker could not have detected a partial
batch). The random-window runs in the section above predate this change and used
the constant-based arm, so they stand. It is written down here because the
honest version of "zero partial batches" is the one from the corrected
checker.

| | SangStore | RocksDB |
|---|---:|---:|
| batch keys per commit | 256 | 256 |
| kills aimed at `txn_open` | 40 | 40 |
| **kills that landed in `txn_open`** | **40 (0 missed)** | **40 (0 missed)** |
| commits applied / acknowledged | 59 / 57 | 38 / 34 |
| child exit signal | 9 (SIGKILL) | 9 (SIGKILL) |
| **lost acks** | **0** | **0** |
| **partially applied 256-key batches** | **0** | **0** |
| **mixed-token batches** | **0** | **0** |
| **counter regressions** | **0** | **0** |
| torn tail: recovered counter | 58 of 59, dropped an **acked** record | 38 of 38, nothing lost |

Every kill landed inside a commit of a 256-key all-or-nothing batch, and not one
of them left a partial batch behind. That is the invariant, now actually tested
rather than assumed. The one difference between the two drivers is the torn-tail
row, and it is the durability contract showing through, not a recovery bug: see
headline 4.

Artifacts: `results/udb-chaos/part-b-sangstore-midcommit/`,
`results/udb-chaos/part-b-rocksdb-midcommit/`,
`results/udb-chaos/part-b-sangstore-fastkill/`, logs
`logs/fc-partb-sangstore4.log` (SangStore mid-commit, corrected),
`logs/fc-partb-rocksdb3.log` (RocksDB mid-commit, corrected),
`logs/fc-partb-sangstore2.log` (fast-window SangStore),
`logs/fc-partb-rocksdb2.log` (first, superseded RocksDB mid-commit run).

Reproduce:

```sh
udb-chaos-crash --driver sangstore --wal-file wal.log --batch-keys 256 \
  --kill-on-phase txn_open --iterations 40 --min-kill-ms 200 --max-kill-ms 800 \
  --seed 20260928 --db <fresh dir> --work <fresh dir>
```

## Reproducing a failure

Every run is seeded (`--seed 20260928`, and the `reset_peer` toxic carries the
same seed in its config). The `reset_peer` toxic's per-connection RNG mixes the
recorded seed with a random component, so an individual reset is not
byte-reproducible; the configuration, the workload and the kill schedule are.
Part B replays exactly: `--seed 20260928` reproduces the kill schedule.

The three findings replay with:

```sh
# 1. Postgres double apply under reset_peer 5% (seed 20260928)
udb-chaos-pg --pg-url … --counter-mode atomic-add --prefix run1 --tasks 4 --ops 40 \
  --seed 20260928 --only reset-peer-5pct
# → invariant 1 violated: "counter is 365 but 160 commits were acknowledged"

# 2. read-modify-write lost updates (seed 20260928)
udb-chaos-pg --driver sangstore --db <fresh dir> --counter-mode rmw --prefix sang1 \
  --tasks 4 --ops 40 --only control --seed 20260928
# → invariant 1 violated: "counter is 41 but 160 commits were acknowledged"

# 3. crash recovery, both embedded drivers (seed 20260928)
udb-chaos-crash --driver sangstore --wal-file wal.log --iterations 30 \
  --min-kill-ms 20 --max-kill-ms 900 --seed 20260928 …
```

## Limits

* **DEBUG builds throughout.** Latencies are a correctness signal only. No
  release measurement was taken and none of these numbers should be compared to
  Rivet's published claims.
* **SangStore was measured at branch tip `a409a9e`** (one commit after the
  verified `c5c8154`), not at `ac8f89d`, which was held back on instruction
  because its known bugs would have made any crash result meaningless. It is
  `sangstore-v1`: a contract-passing shell — std `BTreeMap` + write-ahead log +
  base snapshot — with **no sangdb or hashtrinity code in it**. Nothing in this
  report is a measurement of sangdb or hashtrinity.
* **One host, loopback-only faults.** The toxic proxy runs in the same process
  as the workload on `127.0.0.1`; there is no real NIC, no MTU loss and no
  packet-level fault.
* **Single-node Postgres only.** No NATS transport, so the multi-node
  `dedup_key` resend path — the one place dedup exists — is untested. Part A
  therefore does not exercise the code that is *supposed* to dedup across a
  failover.
* **The `timeout` toxic is graceful (FIN)** and never fired under this workload.
* **A harness bug was found and fixed mid-run**, recorded rather than hidden:
  verification originally ran a single read transaction, so under `reset_peer`
  the driver's own 10-retry budget could be exhausted and the whole scenario
  aborted with `failed to read final counter` (this is what ended the first
  atomic-add run after `bandwidth-16KiBps`). Verification now retries up to 6
  times and records an unreadable store as a violation. The reset and timeout
  rows come from that rerun; rows 1–7 come from the run before the fix.
  Everything else in the harness is unchanged between them.
* **`results/udb-chaos/part-a/*.json` is the mixed first run**: rows 1–7 were
  overwritten by the atomic-add run, so the `reset-peer-*.json` and
  `timeout-idle-2000ms.json` in that directory are from the read-modify-write
  run. The atomic-add reset rows are in `part-a-reset/`. The trimmed logs in
  `results/udb-chaos/logs/` are the authoritative record of each run.
* The box has no `scaling_governor` exposed and is shared with other people's
  services, so wall-clock numbers carry noise from neighbours.
* **Two mid-commit runs were invalidated by a checker bug and re-run**; see the
  section above. The discarded runs' logs are kept only so the correction is
  auditable, and nothing in this report is sourced from them.
* **Mid-commit kills needed targeting, not luck** — see the section above. The
  4-key default gives a ~0.24 ms commit window; anyone re-running Part B should
  pass `--batch-keys 256 --kill-on-phase txn_open` or they will reproduce the
  same near-zero mid-commit coverage.
* **The RocksDB contention loss is not located, and the investigation was
  bounded on purpose.** Four experiments narrowed it to "a missed conflict on a
  shared key, roughly 1 in 400 commits, on the RocksDB driver only". Four
  further candidates are ruled out in the write-up, including one killed by
  `reset()` being dead code. No mechanism is claimed, and no fix is attempted —
  this is a report, not a repair.
* **The RocksDB anomaly is resolved, not rounded away.** It looked like a rare
  3-of-160 loss in one run and an exact result in another; 15 repeats show it is
  the same `Snapshot` behaviour as the other drivers (12 of 15 lost updates).
  The two exact runs were the outliers, which is why a single repeat is not
  evidence of anything — including for the numbers in this report.
* **No SangStore defect was found.** The earlier attribution of the
  read-modify-write loss to SangStore was incorrect and is corrected above; at
  `Serializable` reads SangStore is exact (160/160).

## Files

* `engine/packages/udb-chaos/**` — the new crate
* `Cargo.toml` — one added workspace member line
* `engine/packages/universaldb/src/driver/sangstore/**` — merged from
  `/root/rivet-sangstore` branch `sang/sangstore`, unmodified by this task
* `results/udb-chaos/**` — every measurement in the sangdb-bench JSON schema,
  plus the trimmed run logs
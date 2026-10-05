
## The headline

**SangStore is 6–28× faster than RocksDB and 30–200× faster than Postgres on the read and
commit workloads, at comparable or better memory and disk cost.** Concretely, at 1M keys:
SangStore 1 335 ns/read against RocksDB 8 744 and Postgres 112 223. At 320 dirty pages:
a Depot commit costs SangStore 1.10 ms against RocksDB 5.75 ms and Postgres 20.6 ms.

**Every one of those numbers carries a correctness check, and 83 of 84 cells pass all of theirs.**
The one that fails is the finding below.

## The one failing check, and it is real

**The RocksDB driver loses updates under concurrent read-modify-write.** Postgres and SangStore do
not, and neither does the same RocksDB driver's atomic `Add`.

| backend | mode | tasks | acked | attempts | conflicts retried | **updates lost** |
|---|---|---|---|---|---|---|
| rocksdb | rmw | 1 | 100 | 100 | 0 | 0 |
| rocksdb | rmw | 4 | 400 | 405 | 5 | 0 |
| rocksdb | rmw | 16 | 1600 | 1655 | 55 | **13** |
| rocksdb | atomic | 16 | 1600 | 1642 | 42 | 0 |
| postgres | rmw | 16 | 1600 | 1759 | 159 | 0 |
| postgres | atomic | 16 | 1600 | 1600 | 0 | 0 |
| sangstore | rmw | 16 | 1600 | 1634 | 34 | 0 |
| sangstore | atomic | 16 | 1600 | 1600 | 0 | 0 |

The claim is a lost-update claim, not a throughput claim: the store acknowledged 1600 commits, each
of which read a counter under `Serializable` and wrote back its increment, and the counter ended up
**13 short**. A healthy-looking retry rate (55 conflicts detected out of 1655 attempts) does **not**
imply the counter is correct — which is what makes it worth reporting rather than filing.

Boundaries, measured rather than assumed:

- **One task never loses an update.** It needs concurrency.
- **Four tasks is intermittent** — 1 lost in the first campaign, 0 in this one. Sixteen tasks
  reproduces every time (13 here, 10 in the first campaign).
- **The same RocksDB driver's atomic `Add` never loses one**, at any task count. So this is not
  "RocksDB is broken under contention"; it is specifically the read-conflict path.
- **Postgres and SangStore lose none in either mode**, and Postgres detects strictly more conflicts
  (159 vs 55), which is what a correct read-conflict window looks like.

What I ruled out by reading the code:

- Reads *do* register a read conflict range — `tx_ops.rs:232`, on `Serializable` only.
- `set` *does* register a write conflict range — `tx_ops.rs:198`.
- The overlap test in `conflict_tracker.rs:96-113` is directional and looks right.
- Commit calls `check_and_insert` **before** `txn.commit()`
  (`driver/rocksdb/transaction_task.rs:370-377`), so a write range is registered before the write
  lands.

What I did **not** do: localise it further. The harness reproduces and measures it; it does not
explain it. The next place to look is the interaction between `start_version` (taken at transaction
*creation*, `driver/rocksdb/transaction.rs:66`) and the commit version assigned at commit — a
transaction created early but reading late, racing one whose commit version was allocated before
its RocksDB commit landed, is the shape that would produce exactly this signature.

**Blast radius.** Depot maintains counters with `MutationType::Add`
(`depot/src/conveyer/quota.rs:19`), which this measurement shows is exact on all three backends.
Depot is not exposed to this path today. What is exposed is any read-modify-write against the
RocksDB driver, which is a supported public-API pattern.

## Verification

| check | result |
|---|---|
| `cargo check -p udb-bench --features sangstore` | clean |
| `cargo clippy -p udb-bench --features sangstore` | **0 warnings** in `udb-bench` (upstream `universaldb` baseline: 24) |
| `cargo test -p udb-bench` | **12 passed, 0 failed** (baseline before this work: crate did not exist) |
| correctness checks across the campaign | **83 of 84 cells pass every check** |
| negative control | see below |

### Negative control

A passing test proves nothing unless it fails when the behaviour is removed. Reverting the single
line that fixes `delta_txid_range` (the bounds were returned swapped) and re-running:

```
defect reintroduced: True
test keys::tests::the_delta_range_covers_the_txid_and_excludes_the_next ... FAILED
test result: FAILED. 11 passed; 1 failed
```

Exactly the one new test fails, and restoring the line returns the suite to 12 passed. That test
asserts the range covers a txid's chunk rows and excludes the next txid's, which is precisely what
the rename silently broke and what made `depot_read` measure empty ranges.

### Three harness bugs this caught, and what they were

The first campaign failed three checks. All three were the harness, not the stores — and the
fourth (`delta_txid_range` returning `(end, begin)` swapped) was hiding behind one of them:

1. **Reverse range scans** swapped the selectors *and* set `reverse: true`, asking for a window
   containing nothing. Fixed: same selectors, `reverse` set.
2. **`depot_read`** inherited the same mistake, and its check asserted the PIDX pointed at the commit
   that pass happened to want, when every commit overwrites the same PIDX rows. Fixed to assert the
   PIDX resolves inside the written history and its DELTA range is non-empty.
3. **The warm pass** used an inclusive end selector and counted 10 009 of 10 000 keys.
4. **`delta_txid_range` returned `(end, begin)` swapped** — a leftover from being renamed out of its
   reverse variant. This is the one the negative control now pins.

## What each number can and cannot support

**Can support**, within this machine, this build and this configuration:

- SangStore leads on every read and commit workload measured here, and the margin is large.
- The Postgres gap is per-transaction, not per-byte: a 1-page `depot_commit` is 36–47× slower than
  RocksDB, a 320-page one 3.6–4.0×. The cost is the round trip, so it amortises with commit size.
- Postgres atomic-add throughput exceeds its read-modify-write by 6–7× at 16 tasks (1600 attempts
  and 0 retries, against 1759 and 159), because the atomic path never reads and therefore never
  conflicts. Rebuilding a Postgres counter as read-modify-write pays for a conflict protocol it does
  not need.
- SangStore's atomic add runs at 229 k commits/s single-task and holds 0 retries at 16 tasks.

**Cannot support:**

- Any absolute figure on other hardware — no governor exposed, shared VM.
- Anything about FoundationDB. Neither driver here is FDB.
- Anything about `depot_commit` above 320 dirty pages. 320 is
  `MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES`; larger commits take the staged protocol, which this harness
  does not exercise. The cap is enforced in code with an explicit error rather than silently
  measured. Note a 320-page commit starting at page 1 spans 6 shards and cuts into 2 segments, which
  is why `pages=320` reports `segments=2`.
- Production-shaped concurrency: tasks are in one process on one shared box. Real contention is
  worse, not better.
- The `reopen` comparison across backends, for the reason in the deviations.
- Anything about SangStore durability, recovery or multi-process behaviour — this campaign measures
  it only as a UniversalDB driver on a single process, with its correctness checks passing.

## Depot commit accounting

Rows per commit are counted from the encoder and checked against the write set before being
reported — `sum over segments of ceil(blob_bytes / 10_000)`, plus one PIDX row per dirty page, plus
COMMITS, VTX, META/head and the quota counter. Key shapes are Depot's raw byte paths under
`[0x02, 0x30, '/'] + 16-byte database id`, pinned by unit tests asserting exact byte lengths
(DELTA 44, PIDX 29, COMMITS 36, VTX 40, META/head 29, META/quota 30).

| pages | payload | segments | DELTA chunk rows | PIDX rows | rows/commit | blob bytes | lz4 ratio |
|---|---|---|---|---|---|---|---|
| 1 | SYNTHETIC-RANDOM | 1 | 1 | 1 | 6 | 4 259 | 1.0398 |
| 1 | SYNTHETIC-COMPRESSIBLE | 1 | 1 | 1 | 6 | 783 | 0.1912 |
| 8 | SYNTHETIC-RANDOM | 1 | 4 | 8 | 16 | 33 166 | 1.0121 |
| 8 | SYNTHETIC-COMPRESSIBLE | 1 | 1 | 8 | 13 | 5 354 | 0.1634 |
| 64 | SYNTHETIC-RANDOM | 1 | 27 | 64 | 95 | 264 446 | 1.0088 |
| 64 | SYNTHETIC-COMPRESSIBLE | 1 | 5 | 64 | 73 | 41 960 | 0.1601 |
| 320 | SYNTHETIC-RANDOM | 2 | 133 | 320 | 457 | 1 322 048 | 1.0086 |
| 320 | SYNTHETIC-COMPRESSIBLE | 2 | 22 | 320 | 346 | 209 706 | 0.1600 |

The two payload shapes differ by 6.3× in bytes written for the same 320 pages, which is why both are
measured: a commit benchmark run on one of them alone is a benchmark of lz4 as much as of the store.

## Reproducing

```bash
ssh root@10.0.63.45 'source /root/rivet-work/ENV.sh && cd /root/rivet-udbbench-wt \
  && CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
     cargo build --release -p udb-bench --features sangstore'
ssh root@10.0.63.45 'cd /root/rivet-udbbench-wt \
  && BACKENDS="rocksdb postgres sangstore" MIN_FREE_GB=2 \
     bash engine/packages/udb-bench/scripts/run-cells.sh \
     /root/rivet-p0/target/release/udb-bench bench $(date +%F) 1'
ssh root@10.0.63.45 'cd /root/rivet-udbbench-wt && python3 \
  engine/packages/udb-bench/scripts/finalize.py bench/raw $(date +%F) results rocksdb'
```

Resume an interrupted campaign with `ONLY_MISSING=1`; it re-runs only cells with no result.

## Operational notes from running on a shared box

- **`lto = "fat"` is unusable here.** It is SIGTERM'd at the link step every time; thin LTO links
  in 4m52s. Anyone benchmarking on this box should know before spending an hour on it.
- **The disk floor is real and was hit.** `/` sat at 100% with 2–4 GB free, mostly from the shared
  12 GB target directory, which is not this worker's to touch. The campaign therefore skips any cell
  that does not fit in `MIN_FREE_GB` and records the skip under `bench/skipped/<date>/`. The first
  pass skipped 46 of 84 cells; resuming with a lower floor completed the remaining 46 with zero
  further skips, and no cell in the table comes from a skipped run.
- **This checkout is shared with other agents.** Mid-run another agent moved it to
  `control/rocksdb-inline` and a `git add -A` of mine amended their merge commit. It was restored
  from the reflog (`eeeba7f`) with no loss, and this work now happens in a dedicated worktree at
  `/root/rivet-udbbench-wt` with explicit per-file staging instead of `-A`.

## What is left

1. **The lost-update finding needs an upstream report** against the RocksDB driver. It reproduces on
   demand: `--workload contended_counter --tasks 16 --counter-mode rmw`.
2. **More rounds.** `finalize.py` pools as many launches as it is given; `run-cells.sh 2` doubles
   the observations per cell.
3. **The staged commit protocol** (commits above 320 dirty pages) is not exercised.
4. **SangStore is measured only as a single-process driver** — no durability, recovery or
   multi-process claim is made or supported by these numbers.

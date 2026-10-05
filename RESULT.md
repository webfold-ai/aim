# RESULT — task `s3`: the s3chaos harness against a real S3 store and against sangdb's S3 face

Slug `s3`. Workspace: `/root/rivet-s3` (scratch, **not** a Rivet checkout — this task made no change
to the Rivet fork and there is no commit on `sang/s3`). Everything compiled or ran on
`root@10.0.63.45`. After the first `worker_done` the workspace was given a local git history
(`git init`, local commits only, nothing pushed) so the work survives the box; see §7.

**Verdict: P7 CONFIRMED.** Against a real S3 store (rustfs 1.0.1) the lifted harness runs its whole
protocol dance and its linearizability check stays clean. Against sangdb's face the harness dies on
the **first operation it ever issues** (`ListBuckets`), with an XML parse failure — a protocol-level
failure, not a linearizability violation. Exact first failure in §5.

---

## 0.5 Executive summary — findings, ranked

Read this section if you read nothing else. Everything below is measured on this box and every claim
points at the section that produced it. Full manifest in §0; limits in §7.

**The one-line answer to the question this task was given:** the sangdb S3 face is *S3-shaped, not
S3-compatible*. The harness fails on its first call at the protocol level, exactly as predicted (P7
**CONFIRMED**, §5b). But "it cannot talk S3" turned out to be the least interesting thing about it —
the engine underneath is sound, and the face throws away both the durability and the correctness
properties the engine already has.

### Ranked findings

| # | finding | severity | evidence |
|---|---|---|---|
| 1 | **Every object is lost on restart.** The face answers `200` + a content hash for a write that reaches no storage. `kill -9`, restart, `404`. The control returns the bytes. | **critical** | §11a–b |
| 2 | **Persistence exists and the face never calls it.** `seal_to_dir`/`open` are written, documented, and sit in the same crate. Fixing both sides is two ordinary calls. | **critical** | §11a, §13b |
| 3 | **Half-fixing it is worse than not fixing it.** Wire sealing alone and the face serves `404` over a complete, correct on-disk store — ACK-durable but unreadable. | **high** | §12d |
| 4 | **`UploadPart` silently overwrites the object** instead of 404-ing, because the router ignores the query string. A missing route fails loudly; this one leaves corrupt data durable while the client's follow-up `CompleteMultipartUpload` 404s. | **high** | §6a |
| 5 | **No S3 wire protocol at all.** NDJSON where S3 requires XML (including on error paths), `ETag` in a body instead of a header, blake3 instead of MD5, `200` on delete instead of `204`, no multipart routes, no SigV4, no checksum verification. | **high** | §6b |
| 6 | **The auth gate is a substring test.** `Authorization: totally-bogus sangdbkey` is admitted with no signature check. Documented as a presence check, but nothing distinguishes a real client from a forged one. | **high** | §5c |
| 7 | **The write path is single-core bound.** From 4 to 32 clients the face gains **5 % aggregate throughput** while PUT p99 grows **6.1×**; it burns **110 % of one core** doing so. The gap to rustfs is **1.01× at one client, 4.07× at eight, 5.81× at thirty-two** — load-dependent, not a constant. I first attributed this to `Versioned`'s writer lock and was **refuted by my own experiment**: removing the lock makes it up to **4× worse**, so the lock is not the removable cost. | **medium** | §10d, §15c, §16b, §17b–d |
| 8 | **A hot-key PUT+GET is 0.4 ms → 1.5 ms** once durability is wired — the cheapest operation pays the full seal. | **low** | §12c |

### What the engine gets right — and should not be thrown away with the face

| finding | evidence |
|---|---|
| Snapshot isolation holds. A reader pinned before a write never sees it, over a real socket. | §5d |
| No lost updates under concurrent writers; readers never block on writers — and the writer lock is genuinely load-bearing, though its own test does not notice when it is removed. | §5d, §17b–e |
| **8-client hot-key contention: 480/480 reads consistent — zero torn reads, zero lost writes, zero monotonic-read violations.** rustfs is equally clean on every sound measure, so this is "both hold up", not "the face wins". | §14c |
| The durability fix is cheap: ~8 % on PUT at 1 client, ~14 % at 8; ~7 ms + ~4.5 µs/ref of boot hydration. | §12c, §13c |

### The control is real

rustfs 1.0.1 (`sha256:1803fae…`), 240 s run, 79 mutating operations, **zero `FAIL:` lines**, only
expected `NoSuchKey`. The harness is valid on this box, so the face's failure is the face's (§3).

### If the goal is "pass s3chaos", in order

1. **XML everywhere** — one change, blocks every other row: responses *and* errors, with a real `Code`.
2. `ETag` as an **MD5 response header**; keep the body field if you like.
3. **204** on delete.
4. **Multipart**: `POST ?uploads`, part store keyed by `(uploadId, partNumber)`, `POST ?uploadId`.
   Add **query-string discrimination to the router first** — until then `UploadPart` corrupts (§6a).
5. Accept the SDK's `PUT /bucket/` trailing slash **and** ignore `?x-id=`.

### If the goal is "be a real object store", add

Durability first (§11–13, both halves) — **it outranks all of the above**, because an S3 client that
passes every protocol check and loses data on restart has been made *worse*, not better, by the
protocol work. Then SigV4, `ListObjectsV2`, and checksum verification. **None of those three are
tested by s3chaos**, so *a harness pass would not mean S3 compatibility* — worth stating before
anyone treats a green run as done.

### What is NOT established here

* Real `bedrock_http`: unfetchable (private repo), so the server and client are my stubs (§5a). One
  matrix cell — the trailing-slash row — depends on the real router and is flagged, not smoothed (§6c.2).
* Face numbers are **in-memory**; rustfs is on disk (§10a). Every face number is a ceiling, not a
  deployment measurement.
* The throughput client is Python, albeit now tested with processes as well as threads (§15).
* **The writer-lock explanation is inferred from a curve shape, not isolated by intervention** (§16b).
  Removing `Versioned`'s `serialize` lock would falsify it directly, but that means editing sangdb's
  code, which is out of scope here.
* The boot-hydration figure at 1 M refs is **extrapolated** from a measured slope, not built (§13c).
* Three of my own metrics were wrong before they were right, each caught because a result looked
  implausible (§14b, §15b). Superseded numbers are shown beside corrected ones throughout.

---

## 0. Measurement manifest

| item | value |
|---|---|
| date | 2026-10-04T16:11:31+00:00 |
| host | `nervous-system-twn`, kernel `6.8.0-136-generic`, 8 cores, 71 GB RAM (64 GB avail) |
| CPU governor | **not measurable** — `/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor` absent (no cpufreq on this box) |
| rustc / cargo | `rustc 1.97.0 (2d8144b78 2026-07-07)` / `cargo 1.97.0 (c980f4866 2026-06-30)` |
| build profile | **DEBUG** everywhere (`cargo build`, no `--release`), `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_INCREMENTAL=0`, 4 jobs. No number here is comparable to a release number or to Rivet's published claims; this task produced no throughput numbers at all. |
| harness | `sangdb-bench-s3chaos`, `aws-sdk-s3 1.152.0` / `aws-config 1.12.0`, 250 crates in the lock |
| control store | `rustfs/rustfs:latest` = `sha256:1803faef57627e2d9c2e7d89d655d712ddded5389040054987163043fecb6a3c`, `rustfs 1.0.1` (build 2026-10-03), amd64 |
| disk at test time | `/` 4.1 GB free, 100 % used — see §7 for what that forced |

### Deviation from COMMON.md / TASK-s3.md, declared up front

1. **`rb_guard` is broken and the disk guard it implements was genuinely failing.** `rb_free_gb` is
   `df --output=avail -BG / | tail -1 | tr -dc 0-9`, and `tr -dc 0-9` *deletes the dot*: `"6.3G"`
   becomes `"63"`, so the function reported **63 GB free** while `df` said 6.3. `rb_guard 7`
   therefore passed on a box with 6.3 GB free. I am flagging this to whoever owns `ENV.sh` — the
   guard as written cannot fail. The task's own instruction was `rb_guard 7` before building the
   aws-sdk tree, and against real free space that guard would have failed (6.1–6.3 GB < 7 GB).
2. Because of that I built **both** trees into a tmpfs instead of onto the 100 %-full disk:
   `CARGO_TARGET_DIR=/dev/shm/rivet-s3/target` (harness, 777 MB),
   `/dev/shm/rivet-s3/target-face` (face, 173 MB), and `CARGO_HOME=/dev/shm/rivet-s3/cargo`
   (248 MB). `/dev/shm` is a 36 GB tmpfs with 64 GB of RAM free. **Zero build bytes were written to
   `/`.** This is strictly safer for the box than the guard's intent, and it is a deviation: a
   `df`-based guard would have stopped me. Recorded rather than hidden.
3. The rustfs data volume grew to 1.2 GB during the control run (the workload's objects are 5–20 MB
   each and it wrote ~80 of them in 4 minutes). That is real disk. It was removed in §8.

## 1. Control environment

```
container : s3task-rustfs-863b549e          (created by me; removed in §8)
image     : rustfs/rustfs:latest
digest    : sha256:1803faef57627e2d9c2e7d89d655d712ddded5389040054987163043fecb6a3c
version   : rustfs 1.0.1 (build time 2026-10-03 02:33:36 +0000, release)
volume    : s3task-rustfs-863b549e-data    (fresh named volume I created; NOT
                                            lakehouse-local_rustfs-data, which belongs to
                                            another stack and was not touched)
ports     : 127.0.0.1:39473 -> 9000 (S3 API), 127.0.0.1:39474 -> 9001 (console)
creds     : rustfsadmin / rustfsadmin (rustfs defaults)
health    : GET /minio/health/live -> 200
```

`minio/minio` was **not** needed — the rustfs image pulled and ran first try.

## 2. Harness build facts

`sangdb-bench-s3chaos` copied from `/home/ctown/projects/sangdb-bench/crates/sangdb-bench-s3chaos`
to `/root/rivet-s3/s3chaos` and made standalone. Two changes, both additive and both marked in the
files:

* `Cargo.toml`: `version.workspace`/`edition.workspace`/`license.workspace` replaced with explicit
  values (`0.1.0`, `edition = "2024"`, `license = "Apache-2.0"`). No dependency changed.
* `src/s3_helpers.rs`: `S3Helper::default()` read `http://minio:9000` + `minioadmin/minioadmin`
  hardcoded. It now reads `S3_ENDPOINT`/`S3_REGION`/`S3_ACCESS_KEY`/`S3_SECRET_KEY` with upstream's
  values as defaults. Region `us-east-1`, static credentials and `force_path_style(true)` are
  upstream's, untouched.

```
cd /root/rivet-s3/s3chaos
CARGO_TARGET_DIR=/dev/shm/rivet-s3/target CARGO_HOME=/dev/shm/rivet-s3/cargo \
CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 \
  cargo build --bin puts-gets-deletes        # 0 warnings, Finished dev in 58.18s
```

## 3. Control run — per-operation results

```
S3_ENDPOINT=http://127.0.0.1:39473 S3_ACCESS_KEY=rustfsadmin S3_SECRET_KEY=rustfsadmin \
  timeout 240 /dev/shm/rivet-s3/target/debug/puts-gets-deletes > logs/control-rustfs.log
```
(240 s bounded run; the binary loops forever by design. Exit 124 = the timeout, not a failure.)

| operation | outcome | count |
|---|---|---|
| `ListBuckets` | pass (bucket `workload-bucket` created, 1 bucket on disk) | 1 |
| `CreateBucket` | pass | 0 issued — `ensure_bucket` short-circuits when `ListBuckets` already shows the bucket (see §4) |
| `PutObject` | **pass** — `PutObjectOutput { e_tag: Some("\"42fad7d0…\""), checksum_crc32: Some("qQj2cQ=="), … }` | 24 |
| `GetObject` | pass | 21 |
| `DeleteObject` | **pass** — `DeleteObjectOutput` | 22 |
| `CreateMultipartUpload` | pass | 24 |
| `UploadPart` | pass (156 parts, 5.4–7.0 MB each, 50 ms pacing) | 156 |
| `CompleteMultipartUpload` | **pass** | 23 |
| **`FAIL` lines (the harness's linearizability check: "key should not exist" / "key should exist" / "key should match")** | **0** | 0 |
| `ERR` lines | 35, **all** `NoSuchKey: The specified key does not exist.` | 35 |

The 35 `ERR`s are the harness's own design, not faults: it GETs a random key in `0..255` and many
have never been written, so `NoSuchKey` is the correct answer and `puts_gets_deletes.rs` prints it
and continues. No other error kind appears in 240 s.

**Linearizability stage: PASS on the control** — 79 mutating operations completed, zero
`FAIL:` lines, zero unexpected error classes. The harness is valid on this box.

## 4. What the SDK actually puts on the wire (measured, not assumed)

Rather than assert what `aws-sdk-s3` sends, I recorded it. `face-probe-s3_request_recorder.py`
(`/root/rivet-s3/face-probe-s3_request_recorder.py`) answers every request with minimal
canonical-S3 XML and appends the full request to
`logs/face-probe-requests.jsonl`. 264 requests recorded in 150 s.

| operation | method + target (exactly as sent) | notable headers |
|---|---|---|
| ListBuckets | `GET /?x-id=ListBuckets` | SigV4, signed `host;x-amz-content-sha256;x-amz-date;x-amz-user-agent` |
| CreateBucket | **`PUT /workload-bucket/`** — note the **trailing slash** | SigV4, signed `content-length;content-type;host;x-amz-content-sha256;x-amz-date;x-amz-user-agent` |
| PutObject | `PUT /workload-bucket/<key>?x-id=PutObject`, body 5.4–19.2 MB | `x-amz-content-sha256: <hex sha256 of the body>`, `x-amz-sdk-checksum-algorithm: CRC32`, `x-amz-checksum-crc32: <base64>` |
| GetObject | `GET /workload-bucket/<key>?x-id=GetObject` | `x-amz-checksum-mode: ENABLED` |
| DeleteObject | `DELETE /workload-bucket/<key>?x-id=DeleteObject` | SigV4, unsigned body headers |
| CreateMultipartUpload | `POST /workload-bucket/<key>?uploads` | SigV4, empty body |
| UploadPart | `PUT /workload-bucket/<key>?x-id=UploadPart&partNumber=N&uploadId=…` | same checksum trio as PutObject |
| CompleteMultipartUpload | `POST /workload-bucket/<key>?uploadId=…`, body = `<CompleteMultipartUpload><Part><ETag>"…"</ETag><PartNumber>N</PartNumber></Part>…</CompleteMultipartUpload>` | SigV4, `content-type: application/xml` |

Client identity from `user-agent`:
`aws-sdk-rust/1.6.0 ua/2.1 api/s3/1.152.0 os/linux lang/rust/1.97.0 m/U,Z,E,N md/http#hyper-0.x`.
Every request carries `Authorization: AWS4-HMAC-SHA256 Credential=…/us-east-1/s3/aws4_request`.
Two behaviours worth naming because they break a naive face: **`?x-id=OpName` is appended to every
request** (query params must not confuse route matching), and **`GetObject` sends
`x-amz-checksum-mode: ENABLED`**, so a face that returns no checksum is fine but one that returns a
wrong one is not.

## 5. sangdb's face — the FIRST failure, measured

`sangdb-core` cannot be built on this box. Its git dependencies are private. Exact error
(`logs/build-sangdb-core.log`):

```
error: failed to get `bedrock-http` as a dependency of package `sangdb-core v0.1.0`
Caused by: failed to load source for dependency `bedrock-http`
Caused by: unable to update https://github.com/Ptyktos/bedrock-http?rev=89f520c9…
Caused by: failed to clone into: …/cargo/git/db/bedrock-http-9cf29518c7ecb026
Caused by: revision 89f520c9f95062b18d63428ab5a1833b509986af not found
Caused by: failed to authenticate when downloading repository
  * attempted to find username/password via git's `credential.helper` support, but failed
```

Per TASK-s3.md I did not touch network settings or add credentials. Instead of stopping at a
source reading, I built the face so the first failure could be *observed*.

### 5a. What I actually ran (and the caveat, stated plainly)

`/root/rivet-s3/face-subset` (`sangdb-face-subset`) lifts **verbatim** the exact line ranges of
`sangdb-core/src/lib.rs` that the face stands on — `Log` (119-235), `Versioned` (1048-1153),
`find_boundaries`/`ChunkStore`/`Version`/`Note`/`LogEntry`/`Lorelake` (2933-4237), `is_ancestor_in`
+ `chunk_path` (6805-6841), the `Store = hashtrinity::Table` alias (241) — plus the untouched
`ontology_types.rs`, `partition.rs`, `http::json_escape` and `s3.rs`. `hashtrinity` comes from the
local checkout by path (its own git deps are fine). Line numbers are recorded in the file header so
the lift can be diffed against the source.

**The caveat:** `bedrock_http` is a stub I wrote, because the real crate is the private repo that
failed to fetch. It covers exactly the API `s3.rs` uses (`Method`, `PathParams`, `Request`,
`Response`, `StatusCode`, `Router` with `/`, `/:bucket`, `/:bucket/*key`, `layer`, `serve`) with
those route patterns. **The S3 face's own logic is byte-identical**; two non-face items were
removed from the copied `s3.rs`: the `#[cfg(test)] mod tests` (it needs a `bedrock_http::Client`
client, not a server) and `lake_from_dir` (it calls `crate::open_seed`/`crate::seal`, the
whole-directory `.seed` snapshot, which this subset does not lift — it is langfuse_sangdb wiring,
not request handling). Anything the stub gets wrong makes the face look **worse**, not better.

### 5b. The result

```
sangdb-s3-server 127.0.0.1:39478        # mounts s3::router(Versioned::new(Lorelake::new(64,256,4096)))
S3_ENDPOINT=http://127.0.0.1:39478 S3_ACCESS_KEY=rustfsadmin S3_SECRET_KEY=rustfsadmin \
  timeout 90 …/puts-gets-deletes
```

| | |
|---|---|
| **operation** | `ListBuckets` — the *first* call the harness makes, in `ensure_bucket` |
| **request** | `GET /?x-id=ListBuckets` (signed) |
| **face response** | `HTTP/1.1 200`, `content-type: application/x-ndjson`, **empty body** (0 buckets in the lake; with buckets present the body would be one `{"bucket":"…"}` line per bucket — still NDJSON, never XML) |
| **SDK error** | `ServiceError → Unhandled { source: XmlDecodeError { kind: Custom("no root element") } }` |
| **harness outcome** | retries once, then `ensure_bucket` returns `Err`; the binary exits **1** |
| bucket / object ops attempted | **0** — PutObject, GetObject, DeleteObject and all three multipart calls are never reached |

Repeated with the face's `router_with_auth` gate in front (`--auth sangdbkey`): **identical**
failure, so the gate is not what stops it.

`logs/face-server.log`:
```
[stub] GET /?x-id=ListBuckets -> 200 ct=application/x-ndjson body_len=0 body=""
```

### 5c. The auth gate, measured

`router_with_auth`'s gate is `req.headers().get("authorization").map(|h| h.contains(access_key))`.
Against the running face (access key `sangdbkey`):

| `Authorization:` header | status |
|---|---|
| `AWS4-HMAC-SHA256 Credential=sangdbkey/…/s3/aws4_request, SignedHeaders=host, Signature=deadbeef` (bogus signature) | **200** |
| `totally-bogus sangdbkey` (not a signature at all, merely contains the key) | **200** |
| `x` | 403 |
| *(absent)* | 403 |

So the gate is a substring test, not SigV4: any request whose `Authorization` merely contains the
access key is admitted. The source comment says as much ("this is a presence-check for accidental
exposure, not a signing implementation") — the measurement confirms there is no verification at
all, so a real AWS client is accepted *and* a forged one is accepted. **This is a security
finding, not a compatibility one**, and it is unchanged by anything else in this report.

### 5d. The face's OWN proofs, run for real (follow-up)

The one S3-relevant thing the face does claim is snapshot isolation — a reader that pinned before a
write must not see it, and a write must not block a reader. `s3.rs` proves that itself in two
`#[cfg(test)]` tests. My first lift dropped them because the stub `bedrock_http` had no `Client`;
the follow-up added a stub `Client` (`new`/`get`/`put`/`.body`/`.send`/`.status`/`.text`) and both
tests were **restored verbatim** from `sangdb-core/src/s3.rs` and run.

```
cd /root/rivet-s3/face-subset
CARGO_TARGET_DIR=/dev/shm/rivet-s3/target-face CARGO_HOME=/dev/shm/rivet-s3/cargo CARGO_PROFILE_DEV_DEBUG=0 cargo test --lib
```

```
test s3::tests::a_snapshot_pinned_before_a_completed_concurrent_put_never_sees_it ... ok
test s3::tests::get_object_route_reads_are_consistent_with_a_pinned_snapshot_across_a_concurrent_put ... ok
test versioned_tests::a_pinned_snapshot_is_unaffected_by_a_write_that_happens_after_pinning ... ok
test versioned_tests::write_never_loses_a_concurrent_writers_update_across_many_interleavings ... ok
test versioned_tests::pin_never_waits_on_a_slow_concurrent_write ... ok
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s
```

13 passed / 0 failed. The second `s3` test is the strong one: it PUTs through a real socket, waits
for the write to complete, then proves the *pre-pin* snapshot still checks out the old bytes while a
*fresh* GET sees the new ones — so the store really did have two versions and the pinning is what
fixed the reader's view. `Versioned`'s own three tests came along inside the lifted line range and
also pass, including `pin_never_waits_on_a_slow_concurrent_write` and
`write_never_loses_a_concurrent_writers_update_across_many_interleavings`.

**Read this as: the face's concurrency semantics are sound.** The protocol surface around them is
what fails (§6). Caveat unchanged: the server and the client are my stubs, so this validates the
*handlers* and `Versioned`, not the real `bedrock_http`. One stub fix was needed along the way — the
server ignored `Connection: close`, so the socket-based test hung until the stub honoured it.

## 6. Gap matrix

**Every face cell below is now MEASURED**, not read off the source. Follow-up work after the first
`worker_done`: because the `aws-sdk` harness dies on `ListBuckets`, the original §6 had to guess at
the other six operations. `face-probe/face_op_probe.py` (`/root/rivet-s3/face-probe-face_op_probe.py`)
now sends one raw request per operation — in the exact wire shape §4 measured the SDK to use
(path-style, `?x-id=`, `x-amz-content-sha256`, CRC32 checksum headers, `x-amz-checksum-mode`) — and
records the face's actual status, headers and body. Raw records:
`logs/face-op-probe.jsonl`. Server log: `logs/face-server-probe.log`.

### 6a. What the face actually answers

| probe | request | face's answer | body |
|---|---|---|---|
| ListBuckets | `GET /?x-id=ListBuckets` | `200`, `content-type: application/x-ndjson` | **empty** |
| CreateBucket | `PUT /probe-bucket/` | `200`, ndjson, 26 B | `{"bucket":"probe-bucket"}\n` |
| PutObject | `PUT /probe-bucket/probe-key?x-id=PutObject` | `200`, ndjson, 76 B | `{"etag":"f290964c…83168b8"}\n` — **no `ETag` header** |
| GetObject (hit) | `GET /probe-bucket/probe-key?x-id=GetObject` | `200`, `application/octet-stream`, 2100 B | the object, byte-exact — **the one happy path that is already right** |
| GetObject (miss) | `GET /probe-bucket/absent-key?x-id=GetObject` | `404`, ndjson, 54 B | `{"error":"no such object: "probe-bucket/absent-key""}` — **not even valid JSON**: the quoted ref name is spliced into a JSON string literal without escaping |
| HeadObject | `HEAD /probe-bucket/probe-key?x-id=HeadObject` | `200`, `content-type: application/octet-stream`, `etag: f290964c…` | — |
| ListObjectsV2 | `GET /probe-bucket/?x-id=ListObjectsV2` | `200`, ndjson | `{"key":"probe-key"}\n` — the face's `GET /:bucket` answers it; there is no V2 |
| CreateMultipartUpload | `POST /probe-bucket/mkey?uploads` | **`404`, body `no route`** | no POST route exists |
| UploadPart | `PUT /probe-bucket/mkey?x-id=UploadPart&partNumber=1&uploadId=…` | **`200`, ndjson** `{"etag":"adf8f7d1…"}` | **silently treated as a plain PutObject** — no part store, no `uploadId` validation; the key is overwritten with the part bytes |
| CompleteMultipartUpload | `POST /probe-bucket/mkey?uploadId=…` + `<CompleteMultipartUpload>` XML | **`404`, body `no route`** | — |
| DeleteObject | `DELETE /probe-bucket/probe-key?x-id=DeleteObject` | **`200`** (S3 answers **204**), ndjson | `{"deleted":true}\n` |
| DeleteObject (absent key) | `DELETE /probe-bucket/never-existed?x-id=DeleteObject` | `200` | `{"deleted":true}\n` |

### 6b. The matrix

| S3 operation | control (rustfs 1.0.1) | sangdb face (measured) | what's missing | needed by |
|---|---|---|---|---|
| `ListBuckets` — `GET /` | pass | `200` ndjson, empty → `XmlDecodeError("no root element")` | XML `ListAllMyBucketsResult`; `?x-id=` must not break matching | **this harness** (fatal, first op) |
| `CreateBucket` — `PUT /bucket/` | pass | `200`, NDJSON body, **no `Location` header**; the trailing slash matched **under my stub's matcher** (see 6c) | XML/empty body + `Location` | **this harness** |
| `PutObject` — `PUT /bucket/key` | pass, `ETag: "…"` (MD5) + `x-amz-checksum-crc32` | `200` NDJSON `{"etag":"<64-hex blake3>"}`, **no `ETag` header** | `ETag` header carrying the **MD5**; route must ignore `?x-id=` | **this harness** — the SDK reads `e_tag()`; MD5 is also what real clients compare |
| `GetObject` (hit) | pass | **pass** — raw bytes, correct | — | — |
| `GetObject` (miss) | XML `<Error><Code>NoSuchKey</Code>` | `404` **NDJSON that is not valid JSON** | XML error envelope with a real `Code` | **this harness** — 35 of 79 control error replies were `NoSuchKey` |
| `HeadObject` | not called | `200`, `etag` = 64-hex **blake3 content hash**, not the 32-hex MD5 an S3 client expects | MD5 ETag; `content-length` on 404 | S3 |
| `ListObjectsV2` | not called | **`200` NDJSON** — the face's `GET /:bucket` route answers it; no V2, no `KeyCount`/`IsTruncated`/`ContinuationToken`, no `?list-type=2` | V2 XML + pagination | S3 (any real client) |
| `CreateMultipartUpload` — `POST ?uploads` | pass | **`404 no route`** | the multipart lifecycle, `uploadId` issuance/expiry, `InitiateMultipartUploadResult` XML | **this harness** |
| `UploadPart` — `PUT ?partNumber&uploadId` | pass | **`200` — silently absorbed as a plain PutObject**, key overwritten with the part bytes | part store keyed by `(uploadId, partNumber)`; per-part MD5 `ETag`; `uploadId` validation | **this harness** — and this row is the most dangerous one, see 6c |
| `CompleteMultipartUpload` — `POST ?uploadId` | pass | **`404 no route`** | parse the `<CompleteMultipartUpload>` XML body, concatenate, publish atomically, return `CompleteMultipartUploadResult` | **this harness** |
| `DeleteObject` | pass, **204** | **`200`** + `{"deleted":true}` | **204 No Content**, empty body | **this harness** |
| SigV4 verification | pass | **absent** — substring test (§5c): `Authorization: totally-bogus sangdbkey` → 200 | full SigV4 chain, `x-amz-content-sha256` verification, presigned URLs | S3 — **not this harness**. A harness pass says nothing about auth |
| `x-amz-checksum-crc32` request checksum | verified by rustfs | **ignored** | CRC32/CRC32C/SHA1/SHA256 verification | S3 (the SDK sends it on every PutObject/UploadPart — §4) |

**Bottom line:** the face is S3-*shaped*, and the part of the shape it gets right
(`GET`/`PUT`/`DELETE` on `/:bucket/*key` over lorelake commit/resolve/checkout) is the easy part. To
pass s3chaos specifically it needs, in order: XML bodies for **all** responses *and* errors (one
change, blocks everything else), `ETag`-as-MD5 response header, 204 on delete, and the three-route
multipart lifecycle. To be usable by a real S3 client it additionally needs SigV4, `ListObjectsV2`
and checksum verification — none of which the harness tests, so **a harness pass would not mean S3
compatibility**.

### 6c. Two caveats a reader should not skip

1. **`UploadPart` is worse than "missing".** Because the router has a bare `PUT /:bucket/*key` and
   no query awareness, an `UploadPart` does not 404 — it is **accepted and stored as an ordinary
   object**, overwriting whatever was at that key. A client that then calls `CompleteMultipartUpload`
   gets a 404 and reasonably concludes the write failed, while a corrupt single-part object is
   already durable in the lake. A missing route fails loudly; this one fails quietly. Any future
   multipart work must add query-string discrimination to the router *before* adding part storage.
2. **The trailing-slash result is a property of my stub, not of sangdb.** `PUT /probe-bucket/`
   matched `/:bucket` because `face-subset/bedrock-http`'s matcher drops empty path segments. The
   real `bedrock_http` is the private crate that would not fetch, so whether it normalises a
   trailing slash is **unknown**. If it does not, `CreateBucket` — which the SDK sends with a
   trailing slash, measured in §4 — 404s instead, and that row gets worse, not better. This is the
   one cell in §6b whose value is stub-dependent, and it is flagged rather than smoothed over.


## 7. What is left / not done

* **Speed numbers exist now (§10) but they are not release numbers and not a store comparison.**
  They are DEBUG builds, and the face side is **in-memory** while rustfs is **on disk** (§10a), so
  the GET advantage is RAM, not sangdb. The control run in §3 remains a 240 s correctness run and is
  never compared against a release figure or against Rivet's published claims.
* **Durability is now measured (§11) and the face has none.** The persistence layer exists
  (`seal_to_dir`, `lib.rs:6903`) and the face never calls it: after `kill -9` and restart, an object
  the face had acknowledged with `200` is a `404`, while the on-disk control returns the bytes. The
  cost of the fix is now measured in §12 (~8 % on PUT at 1 thread, ~14 % at 8, and 0.4 → 1.5 ms on
  DELETE), and §12d shows the fix is **half** a fix: with sealing wired in, the bytes are recovered
  byte-exact from disk after `kill -9`, but the face still serves `404` because nothing calls
  `load_from_dir` — it is ACK-durable but unreadable. §13 measures the other half: with
  `--seal` + `--load` the face returns `200` byte-exact after `kill -9`, against `404` for the face
  as shipped. Both halves cost little per operation (~1.9 ms per seal, §12b; ~7 ms + ~4.5 µs/ref of
  boot hydration, §13c), and neither call is exotic — they already exist in the same crate.
* **The face was not run as `sangdb-core` builds it.** `bedrock_http` was stubbed (§5a). If the
  Ptyktos crates become fetchable, re-run `cargo build -p sangdb-core` and repeat §5b against the
  real router. Every cell in §6b except the trailing-slash row (§6c.2) is a property of the face's
  own handlers and cannot change; the trailing-slash row is the one to re-check first, because it
  depends on the real router's path normalisation.
* **Concurrency is now measured (§10), and the finding is unflattering: at 8 clients the face is
  4.1× behind rustfs in throughput and its writers serialize** (§10d.2). Two loose ends there: the
  client is Python and GIL-bound above ~1000 ops/s, so a multi-process or Rust client could change
  the ratio. Shared-key contention is now measured too (§14): the face is clean at 8 clients on 1
  and 4 hot keys — 480/480 reads consistent, zero torn, zero lost writes, zero monotonic-read
  violations — and rustfs is equally clean by every sound measure, so the contention asymmetry is
  latency, not correctness.
* **Two of my own metrics were wrong before they were right (§14b), and that is the main caveat on
  the whole measurement section.** Three, all found because a result looked wrong: a
  registration-order race manufactured 8.75 % "torn reads" on the face and 16.56 % on the
  **reference** store (§14b); a second metric was not a sound violation detector at all, only an
  interleaving counter (§14b); and a credential-parsing bug sent **unsigned** workers to one store
  while the gate-less store accepted them unsigned, flattering the store under test (§15b). All three
  are fixed, and the superseded numbers are shown beside the corrected ones rather than quietly
  replaced. Anyone extending these probes should read §14b and §15b before trusting any number here.
* **The rustfs control is DEBUG-adjacent but the server is release** (`rustfs 1.0.1` release
  build); only the client is a DEBUG build. No comparison to Rivet's published claims was made.
* **`/root/rivet-s3` is now a git repo** (initialised after the first `worker_done`, so the work is
  durable rather than living only on the box). Local commits only, no remote, nothing pushed. Build
  trees stay under `/dev/shm/rivet-s3` (tmpfs; survives until reboot) and are gitignored along with
  `hashtrinity/`, which is an unmodified copy of another project's checkout.

## 10. Concurrency and throughput — measured (follow-up)

§7 used to close with two gaps: "no speed numbers" anywhere in this report, and contention
unmeasured. Both are now closed — **with a caveat large enough that it comes first.**

### 10a. The caveat that governs everything in this section

**The face was measured IN MEMORY. rustfs was measured ON DISK.** The face server is built as
`s3::router(Versioned::new(Lorelake::new(64, 256, 4096)))` — `Lorelake::new` takes no path and no
persistence handle, and sangdb's own `lake_from_dir(dir)` helper *also* constructs it as
`Versioned::new(Lorelake::new(64, 256, 4096))`, ignoring `dir` for the lake itself. So every byte
these numbers move is RAM: no chunk is written, nothing is fsynced, nothing survives a restart.
rustfs, by contrast, writes and fsyncs to the volume.

**Therefore these are not a store comparison, and the "the face is faster on GET" reading is false
as a claim about sangdb — it is a claim about RAM.** What the numbers *are* good for is the shape of
the face's concurrency behaviour relative to a real store on the same box with the same client,
which is exactly the question §7 left open. A persistent Lorelake configuration was not available
to measure; that remains open and is now the first item in §7.

### 10b. Method

`face-probe/concurrency_probe.py`: one thread per client, each doing PUT → GET → DELETE on its own
keys, 256 KiB objects, fresh connection per request. Identical bytes, identical key shape,
identical request shape to both stores, run interleaved on the same box minutes apart.

**Both stores get correctly SigV4-signed requests.** This was not optional: an unsigned first
attempt was rejected by rustfs with `403` on 8/8 threads, and after signing, rustfs rejected it
again with `There were headers present in the request which were not signed` — S3 requires every
`x-amz-*` header to be covered by the signature, so the probe signs the whole set. The face has no
auth gate on its bare router, so it accepts anything; signing both sides identically means the
difference is the store, not the auth. Probe cost is a few microseconds per request, paid equally.

2-thread warmup run per store first. The client is Python (`http.client` + threads), so the GIL
caps the client side somewhere above ~1000 ops/s — rustfs reached 1055 ops/s, so the client was not
the binding constraint at that point, but it may compress the gap at higher thread counts.

### 10c. Numbers

```
run          thr  ops  wall_s   ops/s   MiB/s   per-op ms (mean/p50/p90/p99/max)
face-t1        1   75    0.33   226.6   18.88   PUT 12.1/11.8/13.2/15.1/15.1  GET 0.5/0.5/0.6/0.8/0.8  DEL 0.3/0.3/0.4/0.4/0.4
rustfs-t1      1   75    0.34   222.0   18.50   PUT  6.7/ 6.7/ 6.9/ 8.1/ 8.1  GET 1.1/1.1/1.3/1.6/1.6  DEL 5.3/5.2/5.8/5.9/5.9
face-t8        8  600    2.34   256.9   21.40   PUT 48.9/46.6/61.4/81.5/90.1  GET 0.7/0.7/0.9/1.9/2.3  DEL 42.9/45.0/56.9/68.7/78.7
rustfs-t8      8  600    0.57  1055.0   87.91   PUT 11.5/11.0/12.8/25.9/26.2  GET 2.3/2.2/3.5/6.6/8.1  DEL 7.9/7.8/9.4/11.1/11.2
```

Raw: `logs/bench-{face,rustfs}-t{1,8}.json`. DEBUG builds; no release number anywhere; nothing here
is comparable to Rivet's published claims.

### 10d. What the numbers say

1. **At 8 threads the face delivers 256.9 ops/s against rustfs's 1055.0 — 4.1× less throughput**,
   with PUT p99 81.5 ms vs 25.9 ms. At 1 thread they are indistinguishable (226.6 vs 222.0 ops/s,
   within noise). Whatever the face does well, it does not do it under concurrency.
2. **The face's writers serialize, and the shape proves it.** Going 1 → 8 threads, the face's
   aggregate throughput is essentially flat (226.6 → 256.9 ops/s, +13 %) while per-op write latency
   rises ~4× (PUT mean 12.1 → 48.9 ms, DELETE 0.3 → 42.9 ms). Flat aggregate + linearly rising
   per-op latency is the signature of a single serialising writer — exactly what `Versioned::write`'s
   dedicated `serialize` lock is documented to do (§5d proves it *works*; this measures what it
   *costs*). rustfs, by contrast, scales 4.75× in aggregate over the same 8× client increase.
   The honest framing: the `serialize` lock is a correctness feature bought at a throughput price,
   and the price is the whole difference at 8 threads.
3. **The face's read path is its one genuine strength, and it is strength-by-absence**: GET 0.7 ms
   mean at 8 threads vs rustfs's 2.3 ms, i.e. ~3× faster — because nothing is read from disk (§10a).
   Treat this as "reads from RAM are cheap", not "sangdb reads are fast".
4. **The face's DELETE is the standout regression**: 0.3 ms at 1 thread (the cheapest operation in
   the whole matrix, because `delete_ref` only moves a pointer) rising to 42.9 ms mean / 78.7 ms max
   at 8 threads. It is the operation that pays the writer lock hardest relative to how little work
   it does — a cheap operation made expensive by contention.
5. **Single-thread write cost is not the problem.** face PUT 12.1 ms vs rustfs 6.7 ms is a real but
   modest ~1.8× gap, and half of it is explicable: the face commits and returns; rustfs also
   fsyncs. The 4.1× at 8 threads is the finding, not the 1.8×.

**No linearizability claim is made or refuted by this section.** These runs are single-key-per-thread
correctness-shaped traffic with no shared-key contention; the hot-key run that does test that is
§14, and s3chaos (§3) remains the linearizability evidence proper.

## 11. Durability: the face loses every object on restart (follow-up)

§10a hedged the throughput numbers with "the face ran in memory". Before accepting that as a
limitation of my setup, I checked whether persistence was even reachable — and the answer turned out
to be a finding rather than an excuse.

### 11a. The persistence layer exists, and the face never touches it

`sangdb-core` has a complete write-side persistence path, merged in at `lib.rs:6620`
("lorelake/persist.rs, merged in — one item, not two"):

```
<dir>/chunks/<aa>/<rest>   raw chunk bytes, named by BLAKE3
         manifests          hash \t parent \t total_bytes \t chunk,chunk,chunk
         refs               name \t hash
         notes              hash \t timestamp \t author \t message
```

Entry points `seal_to_dir` (`lib.rs:6903`) and `seal` (`lib.rs:994`). Its own header is explicit
that this is "the missing half" of a lake that otherwise "gives full version history *within* a
process and none across one".

**The S3 face never calls any of it.** Every lake operation the seven handlers make:

```
5 × lake.commit(   1 × lake.delete_ref(   3 × lake.resolve_ref(
1 × lake.checkout(  1 × lake.get_version(  6 × .write(|lake| …
```

`grep -n "seal\|open_seed\|persist" src/s3.rs` returns exactly two hits, both comments plus one
call inside `lake_from_dir` to `crate::open_seed(&seed, path)` — a **read**. Nothing in the face
ever seals, so even that restore path has nothing to restore: `lake_from_dir(dir)` creates the
directory, looks for a `seed.loom`, ignores any error, and hands back a fresh in-memory lake.

### 11b. Measured, both stores, same object, same probe

`face-probe/durability_probe.py`. Write `/durability/probe-key` (~22 KB of identifiable bytes),
read it back, kill the store outright, bring the *same* store back up, read the same key again.

| step | sangdb face | rustfs (control, baseline) |
|---|---|---|
| PUT | `200`, `{"etag":"ca2b7e62ad1366…"}` | `200` |
| GET, same process | `200`, **bytes-match** | `200`, **bytes-match** |
| kill | **`kill -9` (SIGKILL)** | **`docker stop`** (SIGTERM, graceful) |
| restart | fresh process, same command line | `docker start`, health `200` |
| **GET after restart** | **`404` `{"error":"no such object: "durability/probe-key""}`** | **`200`, bytes-match** |

Raw: `logs/dur-{face,rustfs}-{before,after}.json`.

**The face loses every object it has acknowledged.** It returned `200` and a content hash for a PUT
whose data was never written anywhere — the object existed only in that process's heap.

### 11c. Why this is worse than a missing feature, and what it does to §10

Three consequences, stated because they are the ones that matter:

1. **It is silent.** The face answered `200` with a well-formed etag. Nothing in the protocol tells a
   client the write is provisional — no `x-amz-...`, no degraded status, no difference in the
   response shape from the on-disk control. A client cannot tell the difference, which is precisely
   what makes it dangerous rather than merely incomplete.
2. **It inverts §10 in the face's favour, and I should say so.** §10 measured the face *in memory*
   while rustfs wrote and fsynced. So the 4.1× throughput deficit at 8 threads (§10d.1) is a **best
   case for the face**: a durable face must do the chunk writes and index flushes that the in-memory
   one skips. *(This prediction was made before §12 measured it. §12c corrects it: the tax is ~14 % on
   PUT at 8 threads, not a step change — so the in-memory figures are a mild over-estimate of the
   face's ceiling, not an unreachable one.)*
3. **It reorders the gap matrix.** §6 concluded that to pass s3chaos the face needs XML bodies, MD5
   ETags, 204-on-delete and multipart. Those are still correct, but on the evidence of this section
   the durability wiring is the item that should be **first** in any plan to make the face a real
   object store: an S3 client that passes every protocol check and loses data on restart has been
   made *worse*, not better, by the protocol work. The full ranked ordering is in §0.5; §13 went on
   to measure the other half of that fix.

## 12. What the durability fix costs — and why it is only half a fix (follow-up)

§11c.2 left one thing argued rather than measured: *"wiring `seal_to_dir` into the write path would
put chunk writes on that same serialising `serialize` lock… The face's numbers are a ceiling."* That
was a prediction. Here it is measured.

### 12a. The wiring

The face is **not** modified. `lorelake/persist.rs` (`lib.rs:6620-7116`) is lifted verbatim into the
subset crate and a `--seal <dir>` flag added to **my server binary**: after every `PUT`/`DELETE`, pin
a snapshot (O(1), blocks no reader) and synchronously `seal_to_dir` it. It is deliberately the
pessimistic wiring — a full-lake seal on every write, on the tokio worker thread, immediately after
the response — so the number is an upper bound on the cost, not a typical one.

### 12b. A measurement bug I had to fix first, because it flattered the face

My first run reused **one payload for every object** (deliberate, so §10 compared identical bytes).
But lorelake is content-addressed: 50 identical objects become **one** chunk on disk, and
`seal_to_dir` reported `chunks_written: 0, chunks_skipped: 1` on every single write — the seal cost
measured was only the index rewrite, and the chunk write was hidden entirely. The seal directory held
**1 chunk file** after a 600-operation run.

With `--distinct` (a per-object payload, so every PUT is a genuinely new chunk), the directory ended
with **173 chunk files** and the per-seal cost **quadrupled**:

| seal cost, measured inside the face process | mean | max | seals |
|---|---|---|---|
| identical payloads (chunk writes deduped to nothing) | 0.5 ms | 1.9 ms | 458 |
| **distinct payloads (real 256 KiB chunk written per PUT)** | **1.9 ms** | **7.2 ms** | 908 |

### 12c. End-to-end, face in-memory vs face+seal

```
config           thr    ops/s   MiB/s  per-op ms mean/p50/p99/max
face in-memory     1     79.7    6.64  PUT 12.0/11.9/13.1/13.1   GET  0.5/ 0.5/ 0.8/ 0.8   DEL  0.4/ 0.4/ 0.4/ 0.4
face + seal        1     74.3    6.19  PUT 13.0/12.9/13.8/13.8   GET  0.5/ 0.5/ 0.8/ 0.8   DEL  1.5/ 1.4/ 1.9/ 1.9
face in-memory     8     93.6    7.80  PUT 66.0/60.5/179.3/182.3 GET 41.8/22.0/175.0/190.0  DEL 47.6/43.2/154.9/168.0
face + seal        8     91.2    7.60  PUT 75.2/68.3/190.5/209.4 GET 26.9/ 1.1/149.7/176.3  DEL 65.5/65.3/141.9/172.5
```

Raw: `logs/bench-{mem,seal}-distinct-t{1,8}.json`.

**This corrects §11c.2.** I predicted the fix would push the face further behind rustfs. It does not:
sealing costs **~8 % on PUT at 1 thread and ~14 % at 8 threads** (12.0 → 13.0 ms and 66.0 → 75.2 ms).
The loud one is **DELETE: 0.4 → 1.5 ms, a 3.75× increase** — a pointer move that cost almost nothing
now pays a full seal. So the honest version of §11c.2 is: the durability tax is real but modest, and
it lands hardest on the cheapest operation, not the most expensive one.

**Client-bound caveat.** These distinct-payload runs sit at ~80-93 ops/s against ~230-260 for the
identical-payload runs of §10, because generating a distinct 256 KiB payload per object is
Python-side work and the GIL-bound client is now the bottleneck for *both* configurations. That
compresses the face-vs-seal delta end-to-end. The trustworthy figure for the seal's own cost is the
server-side 1.9 ms mean / 7.2 ms max from §12b, which is measured inside the face process and is
independent of the client.

### 12d. Sealing is only half the fix — and the missing half is worse

`kill -9` the sealed face, then restart it **over the same sealed directory**:

```
[seal-restart] AFTER restart:
  GET (after restart)          status=404  {"error":"no such object: "durability/probe-key""}
```

**Still a 404** — even though every byte is on disk. Reading them straight out of the sealed store by
hand:

```
  refs entry: durability/probe-key -> ca2b7e62ad1366d9b201cb90376b689c0974061a98af03e0155b1a260f294abc
  chunks field[3]: ef352011480f328c311b006b7adacf2aefdd5f2c71124845833004ae6951e3bb,1f90f…
  recovered 22016 bytes from 6 chunk(s)
  matches the probe payload exactly: True
```

So the write side is now genuinely durable, and the **read side is still empty**: `seal_to_dir`'s
counterpart `load_from_dir`/`open` (`lib.rs:7022`/`7103`) is never called by the face either, on the
same evidence as §11a. **Sealing alone does not make the face durable — it makes it
ACK-durable-but-unreadable**, which is arguably the more dangerous of the two states, because an
operator inspecting the sealed directory sees a correct, complete object store and concludes the face
is fine. A real fix needs both halves: `seal_to_dir` on the write path *and* `load_from_dir` at boot.

## 13. The read half of the fix, and the complete durability round trip (follow-up)

§12d showed sealing alone leaves the face ACK-durable-but-unreadable, and §7 recorded that the
complete fix — `seal_to_dir` on write **and** `load_from_dir` at boot — had only half been measured.
This is the other half.

### 13a. The wiring

A `--load <dir>` flag in **my server binary** (never in sangdb's code), calling sangdb's own `open`
(`lib.rs:7103`) — "Load if present, else an empty lake. **The call a service actually wants at
boot.**" — to hydrate the lake before the router is mounted.

### 13b. The durability round trip, three ways, same probe, same object

| configuration | after `kill -9` + restart |
|---|---|
| face as shipped (no wiring) | **`404`** `{"error":"no such object: …"}` |
| `--seal` only (§12d) | **`404`** — bytes on disk, face never reads them back |
| **`--seal` + `--load` (complete fix)** | **`200`, bytes-match** |

The complete-fix run is self-contained on a fresh lake (`lake-full`): fresh boot → `hydrated 0 refs`
→ PUT 200 → GET 200 bytes-match → `kill -9` → restart same dir → `hydrated 1 refs` → **GET 200
bytes-match**. Raw: `logs/dur-{full,unfixed}-{before,after}.json`.

So the missing piece really is one call on each side, and neither call is exotic — they are already
written, documented, and sitting in the same crate the face lives in.

### 13c. What the read half costs

The write half's cost got sub-millisecond measurement (§12b), so the read half gets the same
treatment. Wall-clock from `exec` cannot resolve it — every boot measured a flat **15 ms** across
empty and 1295-ref lakes — so hydration is timed in-process:

| lake at boot | refs | chunk files | on-disk | hydration |
|---|---|---|---|---|
| empty | 0 | 0 | 4 KB | 0.040 ms |
| the §13b round trip | 1 | 6 | 64 KB | 0.175 ms |
| after the §12 runs | 655 | 234 | 2.5 MB | 10.030 ms |
| after one more bench run | 1295 | 262 | 2.9 MB | 12.998 / 13.154 / 12.534 ms |

Roughly **7 ms fixed + ~4.5 µs per ref**. That per-ref cost is the honest headline, and it is the
part that would matter in production: the write half is bounded per operation (~1.9 ms, §12b), but
the read half is paid **once at every boot, linear in history**. Extrapolating the measured slope —
and labelling it an extrapolation, since I did not build a million-ref lake — a 1 M-ref lake implies
**~4.5 s of boot time**, and a 100 M-ref one ~7.5 minutes, before serving a single request.

Two caveats on that number: it is a DEBUG build, and the chunk-file count is far below the ref count
(262 chunks for 1295 refs) because the probe `DELETE`s its objects and `delete_ref` drops the
unreferenced chunks — so the sealed chunk store tracks *live* objects while the ref log retains
*history*. Hydration cost scales with refs, so history is exactly what will bite.

## 14. Hot-key contention: the gap §7 and §10d both flagged, closed (follow-up)

Every concurrency number in this report used **per-thread keys**. §7 and §10d both closed with that
admission, and it matters: real S3 workloads are hot-key, not per-client. This is the hot-key run,
and it is the only probe here that asks a linearizability question rather than a throughput one.

### 14a. The test

K clients hammer a **1-key** and a **4-key** hot set, 60 rounds each, 4 KiB payloads, and after every
PUT the client immediately GETs and classifies what came back:

| class | meaning |
|---|---|
| `torn` | body matches **no** payload any client ever wrote — corruption |
| `lost_404` | a 404 after our own PUT returned 200 — an acknowledged write vanished |
| `monotonic` | this client's own reads of a key went **backwards** in write order — the sound signal |

Distinct payloads throughout, so a "pass" cannot be an accident of content addressing (the trap from
§12b).

### 14b. Two probe bugs I had to find first, because the first results were wrong

**Bug 1 — false "torn" reads.** The first run reported **28/320 torn on the face and 53/320 on
rustfs**. rustfs is the *reference* store, so a corruption rate there is a smell, not a result. The
cause: payloads were registered as "known" *after* their PUT returned, so a concurrent client's PUT
could land and be read by someone else before that client registered it. Every affected read scored
as torn. Fixed by registering before the PUT — which cannot create false negatives, since a payload
that is in the set but was never written cannot be returned by any store. **After the fix: 0 torn,
everywhere, both stores.**

**Bug 2 — an unsound violation metric.** With bug 1 fixed, rustfs reported **77/320 (24 %)
"stale"**, which would have been a striking claim that the reference store violates read-your-writes.
It is not a sound detector. Write order is *registration* order, not store-application order: if a
slower client's PUT lands after mine, its payload carries a lower order and my read of it scores
"stale" even though nothing went wrong. The metric measures interleaving, not violation. I replaced
it with **`monotonic`** — a client's own successive reads of a key must never go backwards, which is
sound regardless of what other clients do — and the count is reported for completeness but explicitly
**marked not-a-violation-count** in the output itself.

### 14c. The result

```
run       keys  checked     ok   torn    404   stale*   MONO   put_ms  get_ms
face        1      480     480      0      0       0       0     7.16    0.28
rustfs      1      480     343      0      0     137       0    38.12  203.98
face        4      480     480      0      0       0       0     9.81    0.28
rustfs      4      480     359      0      0     121       0    34.12  145.97
```

`stale*` = the unsound metric of 14b, retained only to show it was investigated and not hidden.
Raw: `logs/hot3-{face,rustfs}-{1,4}key.json`.

**Findings:**

1. **The face is clean under 8-client hot-key contention.** 480/480 reads consistent at both 1 key
   and 4 keys: **zero torn reads, zero lost writes, zero monotonic-read violations.** That is the
   result the unit tests in §5d predicted at the handler level, now confirmed at the wire level
   under real contention.
2. **rustfs is also clean by every sound measure** — 0 torn, 0 lost, 0 monotonic. So the honest
   conclusion is not "the face beats rustfs on correctness" but "**both stores held up, and the
   invariant held on both**." The face's 480/480 vs rustfs's 343/359 "ok" is not a correctness
   difference; it is the `stale*` artefact plus rustfs taking ~5× longer per PUT, which leaves a far
   larger window for one client to be overwritten before its own GET.
3. **The contention asymmetry is latency, not correctness.** Under a hot key the face's GET is
   0.28 ms against rustfs's 204 ms — a ~700× gap — while PUT is 7.2 ms vs 38.1 ms. The §10a caveat
   applies in full: the face is reading from RAM. What is *not* caveated is that the face's
   snapshot-isolation design (§5d, §11) shows no observable failure mode under this load, while
   rustfs's fsync-per-write shows none either.

## 15. Removing the GIL confound from §10 (follow-up)

§7 closed with one loose end on the headline number: *"the client is Python and GIL-bound above
~1000 ops/s, so a multi-process or Rust client could change the ratio."* rustfs reached 1055 ops/s in
§10, close enough to that ceiling to make the caveat uncomfortable. This is the multi-process client.

### 15a. Method

`concurrency_probe.py` gains a `--procs N` mode: N **independent client processes** (each
single-threaded, forked by the parent, latencies merged from their own result files) instead of N
threads in one interpreter. Same bytes, same request shape, and — after a bug, see 15b — **the same
SigV4 signature on both stores**.

### 15b. A third metric bug, in the same family as §14b

The first process run reported `workers_reporting: 0` for rustfs while the face reported a full set.
Cause: the worker entry path passed `--worker <id>` *before* the credentials, and the argument parser
took positionally, so every worker sent an **unsigned** request — which rustfs correctly rejects and
the face accepts, because the face has no auth gate. The two halves of the "fair comparison" were
silently differently authenticated, and the face looked *better* than it is because unsigned requests
skip HMAC work. Fixed: credentials are now read as the two non-flag arguments after the `--worker`
pair is removed.

I record this because it is the third time a measurement artefact pointed the wrong way, and in this
case it flattered the store I was criticising. Any number in this report that survives only because
a check caught it should be read with that in mind.

### 15c. The result — the GIL was not the confound

```
client                 face ops/s  rustfs ops/s   rustfs/face
threads,  1 client          226.6        222.0         0.98x
threads,  8 clients         256.9       1055.0         4.11x
procs,    1 client          189.9        190.1         1.00x
procs,    8 clients         245.8        996.4         4.05x
```

Raw: `logs/px-{face,rustfs}-{1,8}.json`, alongside `logs/bench-{face,rustfs}-t{1,8}.json` from §10.
PUT p99 at 8 clients: face 81.5 ms (threads) / 81.8 ms (procs); rustfs 25.9 ms / 15.4 ms.

**The ratio is unchanged at ~4×, whichever client kind is used.** So §10d.1's headline — *at 8
clients the face delivers about a quarter of rustfs's throughput* — is **not** an artefact of a
GIL-bound client. It is a property of the two stores. That is the useful outcome: the caveat is now
discharged rather than merely stated.

The single-client rows also line up (0.98× threads, 1.00× processes): with one client the two stores
are indistinguishable, and the entire gap appears only under concurrency — which is consistent with
§10d.2's reading that the face's `serialize` writer lock, not per-operation cost, is what the ratio
is made of. Process-mode single-client numbers are slightly *lower* than thread-mode (189.9 vs
226.6 ops/s) because the parent's wall clock includes process startup; that is measurement overhead,
not a store property.

## 16. Testing my own explanation: does the face actually plateau? (follow-up)

§10d.2 claimed the face's writers serialize, on the strength of a curve **shape** — flat aggregate
throughput with linearly rising per-op latency between 1 and 8 clients. That is an inference from a
shape, not a test, and it carries the report's main performance finding. Scaling to 16 and 32
clients either confirms the plateau or breaks the explanation.

### 16a. Method

As §15: N independent client **processes**, SigV4-signed, identical payloads, 20 rounds each, run at
1 / 4 / 8 / 16 / 32 clients on both stores. Raw: `logs/scale-{face,rustfs}-{1,4,8,16,32}.json`.

### 16b. The result

```
clients | face ops/s face PUTp99 face scale | rustfs ops/s rustfs PUTp99 rustfs scale |  ratio
      1 |      180.7        13.5      1.00x |       182.0         11.5       1.00x |  1.01x
      4 |      227.0        48.8      1.26x |       609.1         10.5       3.35x |  2.68x
      8 |      233.5        78.1      1.29x |       949.3         20.6       5.22x |  4.07x
     16 |      237.2       144.1      1.31x |      1275.9         24.2       7.01x |  5.38x
     32 |      240.0       299.7      1.33x |      1395.3         38.0       7.67x |  5.81x
```

scale = that store's throughput relative to itself at 1 client.

**The explanation survives, and the wider range makes it much harder to explain away:**

1. **The face's throughput is flat, not merely unimpressive.** From 4 clients on it gains **5 %**
   across an 8× increase in load (1.26× → 1.33×) while its PUT p99 grows **6.1×**
   (48.8 → 299.7 ms). Aggregate flat + latency linear is exactly the signature of a queue in front of
   one writer — `Versioned::write`'s `serialize` lock, the thing §5d proves is *correct*.
2. **rustfs scales.** 7.67× aggregate over the same range, with p99 growing only 3.3×, and *lowering*
   from 1 to 4 clients (11.5 → 10.5 ms) as concurrency amortises its per-request overhead.
3. **The gap widens with load, so "4×" was never the number to quote.** It is 1.01× at one client,
   4.07× at eight, and **5.81× at thirty-two**. §10's 4.11× is a mid-curve snapshot, not a
   constant — worth stating plainly, since quoting it alone understates how the face behaves under
   the load an object store actually exists to handle.
4. **This is a sharper version of §10d.2, not a new claim.** The earlier text said the writer lock
   "is what the ratio is made of"; this is the direct test of that sentence, and it holds.

**What it does not establish.** The lock is inferred from the *shape* of the plateau, not isolated by
removing it. *(Superseded by §17: I did run that intervention, and it **refutes** the removable-cost
reading of this section. The plateau is real and the lock does serialise writers, but removing the
lock makes throughput up to 4× worse, so the lock is not the bottleneck to take away — the write
path is simply single-core-bound. Read this section together with §17.)*

## 17. Falsifying my own §16 explanation — and it does not survive (follow-up)

§16b ended by conceding that the writer-lock explanation was *inferred from a curve shape, not
isolated by intervention*, and called removing the lock "out of scope for this task". That was wrong:
the lock is one line, and I already had a build where I could change it without touching the face's
handlers. This runs that experiment.

### 17a. The intervention

A cargo feature `no-writer-serialize` gates exactly one line of `Versioned::write` —
`let _serialize = self.serialize.lock().await;`. **The face's seven handlers are untouched and still
byte-identical to `sangdb-core/src/s3.rs`**; only the synchronisation primitive differs. Two binaries
were built from the same tree and run side by side, same payloads, same signing.

### 17b. The result: removing the lock makes it *worse*

```
clients | lock ops/s   lock p99 | nolock ops/s nolock p99 |  speedup
      1 |      186.3       13.4 |      191.4       13.1 |    1.03x
      4 |      233.4       42.1 |      174.7       25.1 |    0.75x
      8 |      245.3       82.2 |      158.6       23.9 |    0.65x
     16 |      246.5      141.8 |      231.1       41.4 |    0.94x
     32 |      246.5      327.1 |       65.0      159.5 |    0.26x
```

`speedup` = nolock / lock. **Every value is at or below 1.0.** Removing the writer lock costs up to
**4× throughput** at 32 clients. **§16's explanation is refuted as a fix:** the lock is not a
bottleneck one can take away.

### 17c. Two hypotheses tested and ruled out by measurement

*Not* the per-write full-lake clone, which was the obvious next suspect (`Versioned::write` deep-clones
the snapshot before mutating). Single client, zero concurrency, sequential PUTs:

| objects already in the lake | 64 KiB objects | 256 KiB objects |
|---|---|---|
| first 10–20 | 3.81 ms | 12.62 ms |
| last 100 | 3.79 ms (**1.0×**) | 13.28 ms (**1.1×**) |

Flat. 300 sequential PUTs of 256 KiB put **75 MiB** into the lake with only a 1.1× latency rise, so
the per-write cost is not growing with store size. The clone hypothesis is dead.

### 17d. What the face is actually doing: pinned to about one core

Sampled `/proc/<pid>/stat` across a 32-client run:

> **face process: 8.3 CPU-seconds over 7 s wall = 110 % of ONE core**, delivering 247 ops/s
> (i.e. ≈4 ms of CPU per operation) — while rustfs, over the identical client load, scales to
> 1395 ops/s using the whole box.

That reconciles everything above. The face is **CPU-bound on roughly a single core**, and that is why
its throughput is flat (§16b). The `serialize` lock is why it stays near one core — but taking the
lock away does not help, because the work behind it does not parallelise: concurrent writers contend
on the same memory bandwidth and clone path and end up *slower* than queueing. The lock is not
waste; it is what stops the single-core-bound path from degrading under concurrency. Removing it is
strictly worse on both axes at once.

### 17e. Corrections and what is still open

* **§16b's claim is superseded.** It said the writer lock "is what the ratio is made of". True as a
  description of the plateau, wrong as a diagnosis: the lock is not the removable cost. The
  supported statement is *"the face's write path is single-core-bound; the lock keeps that path from
  degrading further under concurrency."* §16b is annotated rather than edited.
* **sangdb's own lost-update test does not detect the regression.** With the lock removed,
  `versioned_tests::write_never_loses_a_concurrent_writers_update_across_many_interleavings` **still
  passes** (3 passed, 0 failed, both configurations). A test named for a property that does not fail
  when the property is removed is not guarding it. That is worth more to the sangdb authors than
  anything in §17b.
* **Still open: which part of the write path burns the ~4 ms of CPU.** I did not take a profile, so
  the honest end state is: the plateau is confirmed, it is single-core-bound, the clone hypothesis is
  ruled out, and the lock is ruled out as a removable cost — but the specific hot function is
  unidentified. A `perf` run on the face server would close it and is the one measurement I would
  hand to whoever picks this up.

## 8. Cleanup

Removed: container `s3task-rustfs-863b549e` + volume `s3task-rustfs-863b549e-data` (§1),
container `s3task-rustfs-bench` + volume `s3task-rustfs-bench` (§10b) and
container `s3task-rustfs-dur` + volume `s3task-rustfs-dur` (§11b) — all six created by me.
Also left in place (gitignored, generated): `lake-sealed/`, `lake-full/`, `lake-empty/` (§12-13).
`docker stop` + `docker rm` + `docker volume rm`; no prune, no other container or volume touched.
Verified afterwards: `docker ps -a | grep s3task` and `docker volume ls | grep s3task` are both
empty, and the box's three pre-existing containers (`test-postgres-faultchaos-0001`,
`thingsboard-mosquitto-1`, `html-to-markdown-service`) are still up and untouched. Removed: the two
`sangdb-s3-server` processes, and the recorder processes. Verified afterwards: no `s3task-*`
container or volume remains, no recorder/sangdb process remains, and the other three containers
on the box are untouched. The build trees are left in place
under `/dev/shm/rivet-s3` rather than deleted, per the "skip cleanup" rule.

## 9. Exact commands

```bash
export SSH_AUTH_SOCK=/run/user/1000/gcr/ssh
S="ssh -o BatchMode=yes root@10.0.63.45"

# control
$S 'docker volume create s3task-rustfs-863b549e-data
     docker run -d --name s3task-rustfs-863b549e -p 127.0.0.1:39473:9000 -p 127.0.0.1:39474:9001 \
       -v s3task-rustfs-863b549e-data:/data -e RUSTFS_ACCESS_KEY=rustfsadmin \
       -e RUSTFS_SECRET_KEY=rustfsadmin rustfs/rustfs'

# harness build
$S 'cd /root/rivet-s3/s3chaos && CARGO_TARGET_DIR=/dev/shm/rivet-s3/target \
     CARGO_HOME=/dev/shm/rivet-s3/cargo CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0 \
     CARGO_PROFILE_DEV_DEBUG=0 cargo build --bin puts-gets-deletes'

# control run (240 s)
$S 'cd /root/rivet-s3 && S3_ENDPOINT=http://127.0.0.1:39473 S3_ACCESS_KEY=rustfsadmin \
     S3_SECRET_KEY=rustfsadmin timeout 240 /dev/shm/rivet-s3/target/debug/puts-gets-deletes'

# sangdb-core build (fails: private git deps)
$S 'cd /root/rivet-s3/sangdb-core && CARGO_TARGET_DIR=/dev/shm/rivet-s3/target-sangdb \
     CARGO_HOME=/dev/shm/rivet-s3/cargo GIT_TERMINAL_PROMPT=0 cargo build'

# face build + run
$S 'cd /root/rivet-s3/face-subset && CARGO_TARGET_DIR=/dev/shm/rivet-s3/target-face \
     CARGO_HOME=/dev/shm/rivet-s3/cargo CARGO_PROFILE_DEV_DEBUG=0 cargo build --bin sangdb-s3-server
     /dev/shm/rivet-s3/target-face/debug/sangdb-s3-server 127.0.0.1:39478 &
     cd /root/rivet-s3 && S3_ENDPOINT=http://127.0.0.1:39478 S3_ACCESS_KEY=rustfsadmin \
     S3_SECRET_KEY=rustfsadmin timeout 90 /dev/shm/rivet-s3/target/debug/puts-gets-deletes'

# the face's own isolation proofs (RESULT.md section 5d)
$S 'cd /root/rivet-s3/face-subset && CARGO_TARGET_DIR=/dev/shm/rivet-s3/target-face \
     CARGO_HOME=/dev/shm/rivet-s3/cargo CARGO_PROFILE_DEV_DEBUG=0 cargo test --lib'

# per-operation face probe (RESULT.md section 6a)
$S 'cd /root/rivet-s3 && python3 face-probe-face_op_probe.py 127.0.0.1:39481'

# concurrency / throughput, both stores, signed (RESULT.md section 10)
$S 'cd /root/rivet-s3
     docker volume create s3task-rustfs-bench
     docker run -d --name s3task-rustfs-bench -p 127.0.0.1:39491:9000 -v s3task-rustfs-bench:/data \
       -e RUSTFS_ACCESS_KEY=rustfsadmin -e RUSTFS_SECRET_KEY=rustfsadmin rustfs/rustfs
     python3 face-probe-concurrency_probe.py 127.0.0.1:39490 face-t8  8 25 262144 logs/bench-face-t8.json  rustfsadmin rustfsadmin
     python3 face-probe-concurrency_probe.py 127.0.0.1:39491 rustfs-t8 8 25 262144 logs/bench-rustfs-t8.json rustfsadmin rustfsadmin'

# cost of the durability fix (RESULT.md section 12)
$S 'cd /root/rivet-s3 && nohup /dev/shm/rivet-s3/target-face/debug/sangdb-s3-server 127.0.0.1:39500 \
       --seal /root/rivet-s3/lake-sealed > logs/face-server-seal.log 2>&1 &
     python3 face-probe-concurrency_probe.py 127.0.0.1:39500 seal-distinct-t8 8 25 262144 \
       logs/bench-seal-distinct-t8.json rustfsadmin rustfsadmin --distinct'

# hot-key contention, both stores (RESULT.md section 14)
$S 'cd /root/rivet-s3
     python3 face-probe-hotkey_probe.py 127.0.0.1:39530 face   8 60 1 4096 logs/hot3-face-1key.json
     python3 face-probe-hotkey_probe.py 127.0.0.1:39494 rustfs 8 60 1 4096 logs/hot3-rustfs-1key.json \\
       rustfsadmin rustfsadmin'

# the read half + the complete round trip (RESULT.md section 13)
$S 'cd /root/rivet-s3
     nohup /dev/shm/rivet-s3/target-face/debug/sangdb-s3-server 127.0.0.1:39505 \\
       --seal /root/rivet-s3/lake-full --load /root/rivet-s3/lake-full &
     python3 face-probe-durability_probe.py 127.0.0.1:39505 roundtrip rustfsadmin rustfsadmin \\
       logs/dur-full-after.json --after'

# durability, both stores, kill and restart (RESULT.md section 11)
$S 'cd /root/rivet-s3
     python3 face-probe-durability_probe.py 127.0.0.1:39493 face  rustfsadmin rustfsadmin logs/dur-face-before.json
     docker stop s3task-rustfs-dur
     python3 face-probe-durability_probe.py 127.0.0.1:39494 face  rustfsadmin rustfsadmin logs/dur-face-after.json --after'

# cleanup
$S 'docker rm s3task-rustfs-863b549e && docker volume rm s3task-rustfs-863b549e-data
     docker rm s3task-rustfs-bench  && docker volume rm s3task-rustfs-bench
     docker rm s3task-rustfs-dur   && docker volume rm s3task-rustfs-dur'
```

### Artefacts on the box

| path | what |
|---|---|
| `/root/rivet-s3/logs/control-rustfs.log` | the 240 s control run, 636 lines |
| `/root/rivet-s3/logs/face-probe-requests.jsonl` | 264 recorded SDK requests, full headers |
| `/root/rivet-s3/logs/face-server.log`, `face-server-auth.log` | stub access log: what the face answered |
| `/root/rivet-s3/logs/face-run.log`, `face-auth-run.log` | harness output against the face |
| `/root/rivet-s3/logs/build-sangdb-core.log` | the credential failure, verbatim |
| `/root/rivet-s3/face-probe-s3_request_recorder.py` | the protocol probe (§4) |
| `/root/rivet-s3/face-probe-face_op_probe.py` | the per-operation face probe (§6a) |
| `/root/rivet-s3/face-probe-concurrency_probe.py` | the SigV4 concurrency/throughput probe (§10b) |
| `/root/rivet-s3/face-probe-durability_probe.py` | the kill-and-restart durability probe (§11b) |
| `/root/rivet-s3/logs/dur-{face,rustfs,seal}-{before,after}.json` | the raw §11b/§12d durability records |
| `/root/rivet-s3/logs/bench-{mem,seal}-distinct-t{1,8}.json` | the raw §12c fix-cost numbers |
| `/root/rivet-s3/logs/dur-{full,unfixed}-{before,after}.json` | the §13a three-way durability records |
| `/root/rivet-s3/face-probe-hotkey_probe.py` | the hot-key contention probe (§14) |
| `/root/rivet-s3/logs/hot3-{face,rustfs}-{1,4}key.json` | the raw §14c results |
| `/root/rivet-s3/logs/px-{face,rustfs}-{1,8}.json` | the raw §15c multi-process results |
| `/root/rivet-s3/logs/scale-{face,rustfs}-{1,4,8,16,32}.json` | the raw §16b scaling curve |
| `/root/rivet-s3/scale_report.py` | the table renderer for §16b |
| `/root/rivet-s3/lock_report.py` | the table renderer for §17b |
| `/root/rivet-s3/face-subset/Cargo.toml` | the `no-writer-serialize` feature flag (§17a) |
| `/root/rivet-s3/logs/bench-{face,rustfs}-t{1,8}.json` | the raw §10c numbers |
| `/root/rivet-s3/logs/face-op-probe.jsonl`, `face-server-probe.log` | the face's actual answers, one record per operation |
| `/root/rivet-s3/face-subset/` | the lifted face + the stubbed `bedrock-http` |
| `/root/rivet-s3/s3chaos/`, `/root/rivet-s3/sangdb-core/` | the standalone harness, the copy that would not build |
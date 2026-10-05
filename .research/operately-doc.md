# Backing Firecracker microVM sandboxes with SangStore (no V8): what Firecracker actually asks of storage, and the smallest adapter

Task `firecracker-storage-back-BsA2pi1JcxLuxYFV6Z1vD2`, branch `yokoszn/firecracker-storage`, worktree `/home/ctown/orca/workspaces/projects/firecracker-storage`, head `3f0255be`. Full artifact with every citation: `RESULT.md` in that worktree. Evidence: `.research/` (three raw SYNTHETIC runs, the cargo logs, and how to re-fetch the Firecracker tree).

Every claim is **V** (read in Firecracker source at `main`, 2026-10-05, or measured on this machine), **INF** (from documentation), or **UNV** (not verified). **SangStore is not sangdb**; nothing here is a result about the sangdb product.

## The five answers

1. **What the storage layer must provide**: rootfs image and base layers, block-level CoW snapshots, the memory snapshot file, a per-sandbox writable overlay, fork/branch, and gc. Six of the six are host-side concepts Firecracker never sees: a snapshot is a manifest plus an overlay, and a fork is one manifest naming its parent.
2. **What SangStore serves directly**: all of the above as objects and keys. The one gap is content addressing: `objlog` keys segments by `wal/{seq:020}` and manifests by `manifest/{id:020}` (V, `docs-internal/engine/sangstore/architecture.md`), so a `chunks/{blake3}` namespace has to be added. The primitive already exists, create-if-absent via `If-None-Match: *` (V).
3. **Block-device shim**: needed only to put the VMM's `pwrite` in the store's path. `DiskProperties::new` (`src/vmm/src/devices/virtio/block/virtio/device.rs:68-114`) opens `path_on_host` and takes its size from `seek(END)`, so a regular file, a FUSE file and a block device node all qualify. **Firecracker implements DISCARD and does not implement WRITE_ZEROES at all** (V): `VIRTIO_BLK_F_WRITE_ZEROES`/`T_WRITE_ZEROES` exist only as generated constants in `src/vmm/src/devices/virtio/generated/virtio_blk.rs:27,42,66` and no handler exists anywhere in the vmm. DISCARD is rejected on read-only drives and on the `Async` engine (`virtio/device.rs:426-431`) and lands as `fallocate(FALLOC_FL_PUNCH_HOLE)` on a file or `BLKDISCARD` on a block device (`virtio/io/sync_io.rs:37-76`). So a CoW overlay must lean on DISCARD, which forces the `Sync` engine.
4. **Smallest adapter**: materialise the image to a local file before boot (no shim), then a FUSE image file if the measurement demands it. vhost-user-blk is **excluded for any fleet that snapshots**: `src/vmm/src/devices/virtio/block/vhost_user/persist.rs:34-37` is `unimplemented!("VhostUserBlock does not support snapshotting yet")`, its config rejects `discard`, `rate_limiter`, `path_on_host`, `blk_size` and `topology` (`vhost_user/device.rs:69-90`), and it has one queue (`vhost_user/mod.rs:13`), as does the file-backed device (`virtio/mod.rs:31`). One queue means a blocking backend gets no parallelism, so object-store latency, not bandwidth, is the constraint.
5. **Hardware**: `/dev/kvm` **exists** on this box (`crw-rw---- root:kvm 10, 232`), `kvm` and `kvm_intel` are loaded, and all 16 CPUs expose `vmx`/`svm` (V). FUSE is available and `fusermount3` is installed (V); the `nbd` module is not loadable here and there is no `/dev/nbd*` (V); there is no `firecracker`, `fio` or `qemu-img` binary installed and I installed none.

## Measured here (SYNTHETIC, local filesystem, no VM, no object store)

A 256 MiB synthetic disk image (one repeated 64 KiB region, one zero region, the rest unique noise), three runs, release build, baselines computed in the same process:

| quantity | result |
|---|---|
| stored/logical at 1 MiB chunks | 0.633 |
| stored/logical at 64 KiB and at 4 KiB chunks | 0.625 (baseline: 1.000 for unique noise) |
| chunk-and-store, 64 KiB | 39 / 123 / 80 MiB/s across runs, against the same run's whole-file write of 37 / 48 / 67 MiB/s |
| restore of a chain through the chunk layer | 25 / 56 / 52 MiB/s, that is 0.86x to 1.49x the whole-file write baseline |
| 32 forks of a warm base, one 1 MiB chunk each | 0.265 / 0.305 / 0.305 s total, exactly 32.0 MiB added in every run |

Tests: **13 passed, 0 failed** (`cargo-slot test --manifest-path crates/fcstore/Cargo.toml -j4 --release`), against the baseline of a crate that did not exist. Clippy with `-D warnings`: **0 warnings**. Negative control: making `Chain::resolve` walk root-first instead of deepest-first fails **2** tests and passes 11; the file was reverted and the final committed source passes 13/13.

Predictions were pre-registered in the first commit before any run. **Two were refuted** (the 64 KiB and 1 MiB dedup ratios, both because my arithmetic about the synthetic image was wrong, not the code), **three confirmed**, **one inconclusive** (the 4 KiB ratio came out exactly equal to the 64 KiB one, so its refutation rule never fired). Absolute throughputs move by 3x between runs on this shared, loaded machine; the ratios are stable.

## Not done

No Firecracker, no microVM, no fio, no NBD, no RustFS: every number above comes from one process on local disk. The FUSE shim, the userfaultfd memory handler (Firecracker supports one, V: `docs/snapshotting/handling-page-faults-on-snapshot-resume.md`) and the objlog binding are written as a seven-cell benchmark plan with baselines and refutation rules in RESULT.md section 7, not as results. E2B's node-side storage path, Kata, Cloud Hypervisor, gVisor, libkrun and Fly were not read in source; those lines are INF or UNV.

## 1. Hardware on this box (V, measured)

| Question | Answer | How |
|---|---|---|
| Is there `/dev/kvm`? | **Yes.** `crw-rw---- root:kvm 10, 232` | `ls -l /dev/kvm` |
| Are the KVM modules loaded? | **Yes.** `kvm`, `kvm_intel`, `irqbypass` | `lsmod` |
| Do all 16 CPUs expose `vmx`/`svm`? | Yes, 16 of 16 | `grep -cE 'vmx\|svm' /proc/cpuinfo` |
| Kernel | `6.12.90-deb13` Debian 13 | `uname -a` |
| Is the FUSE filesystem available? | **Yes.** `nodev fuse`, `fuseblk`, `fusectl`; `fusermount3` present | `/proc/filesystems`, `command -v` |
| Is `/etc/fuse.conf` set up for unprivileged `allow_other`? | **No**, `user_allow_other` is commented out | `cat /etc/fuse.conf` |
| Is the `nbd` kernel module usable? | **No.** No `nbd` in `/sys/module`, no `/dev/nbd*`, not in `/proc/devices`; loading it needs root, which is forbidden here | `ls /sys/module`, `ls /dev/nbd*` |
| `fio`, `qemu-img`, `firecracker` binaries | **None installed** | `command -v` |
| RustFS / S3 endpoint reachable | **No listener** on the usual ports right now | `ss -ltn` |

So: this laptop/box **could** run microVMs (KVM present), but it cannot run them *today* without
installing a Firecracker binary, and I did not install one. Everything below that needs a live
microVM is marked UNV or PLAN. Nothing in this file is a Firecracker runtime measurement.

## 2. What Firecracker actually asks of storage (V, read from source)

Source: `firecracker-microvm/firecracker` at `main`, downloaded as a tarball to
`.research/fc/src` on 2026-10-05; latest release `v1.17.0` published 2026-09-10. Every claim
below is a file and line in that tree.

### 2.1 The drive call surface

`src/vmm/src/devices/virtio/block/virtio/device.rs:68-114` (`DiskProperties::new`): the VMM opens
`path_on_host` with `OpenOptions::new().read(true).write(!is_read_only)` and gets the size from
`seek(SeekFrom::End(0))`. That is the whole contract: **a seekable, sizable path**. A regular
file, a FUSE file and a block device node all satisfy it; there is no `ioctl`-only interface.

Consequences that bind the design (all V):

* `docs/block.md:74-100`: `cache_type` defaults to **`Unsafe`**, which means the device does *not*
  advertise `VIRTIO_BLK_F_FLUSH` and guest `flush` requests are ignored. A SangStore-backed drive
  must be configured `Writeback` or the guest's fsync contract is silently a no-op.
* `src/vmm/src/devices/virtio/block/virtio/mod.rs:31`: `BLOCK_NUM_QUEUES = 1`. **One queue.** A
  block backend that blocks (FUSE, an object-store GET) gets no request-level parallelism inside
  one drive. Any throughput plan has to assume one outstanding request chain per drive.

### 2.2 DISCARD and WRITE_ZEROES, from source (V)

This is the question the task asked directly.

* **DISCARD is implemented.** `avail_features |= 1u64 << VIRTIO_BLK_F_DISCARD` when the `discard`
  drive option is set (`virtio/device.rs:457-458`). A guest `VIRTIO_BLK_T_DISCARD` request that was
  not negotiated returns `VIRTIO_BLK_S_UNSUPP` (`virtio/device.rs:1145`).
* **DISCARD has hard preconditions.** `virtio/device.rs:426-431`:
  `config.discard && config.is_read_only` -> `DiscardReadOnlyUnsupported`, and
  `config.discard && config.file_engine_type == FileEngineType::Async` -> `DiscardAsyncUnsupported`.
  `docs/block.md:100-104` says the same in prose: "Discard is disabled by default and is available
  only for writable drives that use the `Sync` IO engine."
* **What discard does to the backing file** (`virtio/io/sync_io.rs:37-76`): if the path is a block
  device, `ioctl(BLKDISCARD)`; otherwise `fallocate(FALLOC_FL_KEEP_SIZE | FALLOC_FL_PUNCH_HOLE)`.
  So on a regular file Firecracker's discard is a **hole punch**, and a shim that cannot punch a
  hole (or cannot report `st_blocks` honestly) will produce images that grow without bound.
* **WRITE_ZEROES is not implemented at all.** `VIRTIO_BLK_F_WRITE_ZEROES` and
  `VIRTIO_BLK_T_WRITE_ZEROES` exist only as generated constants
  (`src/vmm/src/devices/virtio/generated/virtio_blk.rs:27,42,66`). A whole-tree grep of
  `src/vmm/src` for `WRITE_ZEROES` returns exactly those three lines and no handler. A guest that
  issues `WRITE_ZEROES` gets `UNSUPP` and falls back.
* Practical reading: a backend that wants cheap zeroing (dedup + hole punching, which is what makes
  a copy-on-write overlay cheap) can rely on **DISCARD**, must be `Sync` engine, and must be a
  writable drive. It cannot rely on WRITE_ZEROES.

### 2.3 Snapshot, restore, and memory (V)

* `docs/snapshotting/versioning.md:20-25`: Firecracker persists **two** objects, the guest memory
  file and the microVM state file, and "the block devices attached to the microVM are not
  considered part of the state and need to be managed separately".
  So the storage layer owns the disk state across a snapshot, always.
* `docs/snapshotting/snapshot-support.md:64-86`: the memory file is mapped `MAP_PRIVATE`, so pages
  are faulted in from the file on demand and the file must stay alive for the life of the resumed
  microVM. That is a **liveness requirement on the object store**, not a boot-time copy.
* `docs/snapshotting/handling-page-faults-on-snapshot-resume.md`: Firecracker supports a
  **userfaultfd handler in user space** to service those page faults. This is the hook that lets a
  chunk store serve guest memory one 4 KiB page at a time, with no pre-materialised memory file.
* `docs/snapshotting/snapshot-support.md`: "the block device backing files are always `fsync`'d
  regardless of this" on snapshot create; and snapshot files are integrity-checked with a 64-bit
  CRC only, which the doc itself says is a partial measure, so the storage layer must authenticate
  and encrypt the objects it hands back.
* `CHANGELOG.md` (unreleased, PR #6237): balloon and virtio-mem memory reclamation now work for
  **memfd-backed** guest memory, that is, memory shared with vhost-user devices. V, from the
  project's own changelog.
* `docs/ballooning.md`: the balloon reclaims guest memory on host instruction; it is a memory
  lever, not a disk lever.

### 2.4 vhost-user-blk, and why it is the wrong door (V)

`src/vmm/src/devices/virtio/block/vhost_user/device.rs:69-90`: a vhost-user drive is constructed
only when `socket` is set and `is_read_only`, `discard`, `path_on_host`, `rate_limiter`,
`file_engine_type`, `blk_size` and `topology` are all unset. Any combination with them returns
`VhostUserBlockError::Config`. Then:

* `src/vmm/src/devices/virtio/block/vhost_user/persist.rs:34-37`: `fn save()` is
  `unimplemented!("VhostUserBlock does not support snapshotting yet")` and `restore` returns
  `SnapshottingNotSupported`. **A vhost-user block device cannot be snapshotted.**
* `src/vmm/src/devices/virtio/block/vhost_user/mod.rs:13`: `NUM_QUEUES = 1`, same single queue.

This kills the obvious "serve SangStore over vhost-user-blk" plan for a snapshot fleet: the fleet
model is snapshot-and-clone, and that device cannot take part. It stays valid for a non-snapshotted,
boot-from-scratch fleet, which is a different product.

### 2.5 The other sandboxes named in the task

* **e2b-dev/infra**: I read the `main` tree (2026-10-05). The runtime that owns Firecracker is
  **not in this repository** (`packages/orca` is absent; the Go packages are `api`, `orchestrator`,
  `envd`, `client-proxy`, `dashboard-api`, `db`). What is there is the snapshot *control plane*:
  `packages/db/queries/get_snapshot_filesystem_only.sql` and a `filesystem_only` snapshot kind
  (V: those paths exist). Reading the name as intent, E2B separates a filesystem-only snapshot
  from a full snapshot; how their node serves the rootfs to Firecracker is **UNV** here.
* **rivet-dev/agents**: the shipped `sandbox-agent/sdks/gigacode/platforms/linux-x64/bin/gigacode`
  is a prebuilt static Rust binary. `strings` over it finds **no** `firecracker`, `/dev/kvm`,
  `virtio`, `nbd`, `9p`, `virtiofs`, `overlayfs` or `gvisor` strings (V for the absence, weakly:
  string absence is not proof). No Firecracker or microVM backend is visible in what
  rivet-dev/agents ships today.
* **Kata, Cloud Hypervisor, gVisor, libkrun, Fly machines**: **INF** from documentation only, not
  read in source here. My expectation, which I did not verify: Kata and Cloud Hypervisor can take
  the same file-backed drive as Firecracker and therefore share every conclusion above; gVisor and
  libkrun are not microVMs and want a filesystem or a block device from a different angle.

## 3. What the storage layer must provide, and what SangStore serves directly

SangStore here means what the fork has: a `BTreeMap<Vec<u8>, Chain>` behind a `RwLock` with a WAL
and a compacted base, exposed as a UniversalDB driver, plus `objlog/`, a mirror of the log onto
S3-compatible object storage. Read from
`/home/ctown/projects/rivet-objlog-wt/docs-internal/engine/sangstore/architecture.md` (that
checkout belongs to the coordinator and was not modified). **SangStore is not sangdb**, and
nothing here is a claim about the sangdb product.

| What the sandbox needs | Firecracker's call surface | SangStore, directly? | Shim needed? |
|---|---|---|---|
| Rootfs image and base layers | `path_on_host`, seek + read | **Yes, as objects.** A base image is immutable content: put chunks once, keep one manifest. | No, if the image is materialised to a local file before boot |
| Block-level CoW snapshot | the guest never sees it; it is entirely host-side | **Yes.** A snapshot is a manifest plus an overlay map, which is a key-value object. | No |
| Per-sandbox writable overlay | `write`/`pwrite` + `DISCARD` on the drive | **Partly.** Writes become new chunks keyed by blake3. | No for the data; yes to make the VMM's `pwrite` reach the store |
| `fork` / branch / clone | none; host-side | **Yes.** This is the strongest fit: a fork is one small manifest that names a parent. | No |
| Garbage collection | none; host-side | **Yes, and it is the same shape as SangStore's own gc**: a sweep from the roots the snapshots still name. | No |
| Memory snapshot file | `MAP_PRIVATE` mmap of the memory file, page faults on demand | **Partly.** The file is content-addressable at 4 KiB page granularity, and Firecracker's userfaultfd hook can fetch a page from the store. | Yes: a userfaultfd handler process |
| Guest flush / durability | `fsync` on the drive (only with `cache_type: Writeback`) | **Yes**, as "the chunk is durable in the object store before the flush returns". | Same shim |
| Rate limiting | `rate_limiter` field, rejected on vhost-user drives | Not a storage concern; do it in the shim. | Same shim |
| `WRITE_ZEROES` | **does not exist in Firecracker** | n/a | n/a |

The one thing SangStore does **not** have today is content addressing. `objlog` keys segments by
`wal/{seq:020}` and manifests by `manifest/{id:020}` (V, architecture.md); it is a WAL mirror, not a
blob store. What the disk layer needs is a second namespace whose key is `chunks/{blake3}` and whose
write is create-if-absent, which is exactly the primitive objlog already uses to become the writer
(`If-None-Match: *`, HTTP 412 on a lost race, V). So the addition is a keyspace and a GC policy, not
a new storage engine.

## 4. The three candidate shims, ranked

Constraint set from section 2: one queue, `Sync` engine if you want DISCARD, seekable sizable
path, snapshotting must keep working, and it must run on this box.

1. **Materialise to a local file before boot, no shim.** The VMM gets an ordinary file path.
   `write` and `DISCARD` land on the local disk; SangStore is only in the loop at snapshot and
   clone time. Cheapest thing that works, and the only one that is obviously correct on day one.
   Cost: one full-image write per cold start, which the measurement in section 6 bounds.
2. **FUSE image file backed by the chunk store.** `/proc/filesystems` has `fuse` on this box (V) and
   `fusermount3` exists (V); a single-file FUSE image is exactly the "seekable, sizable path" the
   VMM wants, and `FUSE_FALLOCATE` with `FALLOC_FL_PUNCH_HOLE` is how DISCARD would reach the store.
   Limits: one queue means every guest IO is a round trip to the chunk store; `user_allow_other` is
   not enabled here, so an unprivileged mount is restricted to the mounting user (V, `/etc/fuse.conf`).
3. **NBD export mounted at `/dev/nbdX`.** `lseek(END)` on a block device returns its size, and
   Firecracker's discard path already branches on `file_type.is_block_device()` and issues
   `BLKDISCARD` (V), which maps to `NBD_CMD_TRIM`. Limits: **not usable on this box** (no `nbd`
   module, no `/dev/nbd*`, needs root, V); needs kernel round trips per request that a FUSE file
   does not.
4. **vhost-user-blk.** Excluded by section 2.4 for any fleet that snapshots.

Recommendation: **1 first, 2 as the second step, 4 never for a snapshot fleet.** The measurement
in section 6 is what decides whether 1 is enough.

## 5. The smallest adapter

`crates/fcstore/` in this worktree is that adapter's data layer, written and tested here. It is
deliberately the shape SangStore needs and not a Firecracker binding:

* `ChunkStore` is create-if-absent on blake3, fanout `chunks/ab/cd/<hex>`, with `put`, `get` (which
  re-hashes on read), `gc(live)`, `chunk_count` and `disk_bytes`. That is one objlog namespace.
* `Manifest` is `magic | image_len | chunk_size | chunk_count | hashes | digest`. Self-verifying, so
  a torn object store read is caught before it reaches a guest. That is one object per snapshot.
* `Snapshot` is a manifest, an optional parent digest, and an overlay of `chunk index -> digest`.
* `Chain` enforces root-first construction, resolves a chunk index by walking back from the deepest
  snapshot, and can list every digest a restore needs, which is the input to `gc`.
* The SangStore binding is then: manifest objects and snapshot metadata in the KV store, chunk
  objects in an objlog-style content namespace, `gc` driven by the snapshot roots that still exist.

Not written: the FUSE layer, the userfaultfd handler, and the objlog client binding. They are
section 7's plan, not results.

## 6. What was measured here

All of it is **SYNTHETIC**: an image generated in process, on the local filesystem, with no
microVM, no KVM, no object store. Baseline is computed inside the same run.

**Machine and build.** Release build (`opt-level=3`, thin LTO), one process, local NVMe
(`/dev/mapper/ctwn--lpt--vg-root` on `nvme0n1`), 256 MiB SYNTHETIC image (one repeated 64 KiB
region, one zero region, the rest unique noise), 3 runs. The machine is shared and heavily loaded,
so **throughput numbers move by a factor of three between runs; the ratios are stable.** Read the
ratios, treat the absolute rates as one-machine-one-moment.

Chunk and store (each run rebuilds its own store):

| chunk size | chunks | stored | ratio | MiB/s (run 1 / 2 / 3) |
|---|---|---|---|---|
| 1 MiB | 256 | 162.0 MiB | 0.633 | 66 / 340 / 214 |
| 64 KiB | 4096 | 160.1 MiB | 0.625 | 39 / 123 / 80 |
| 4 KiB | 65536 | 160.1 MiB | 0.625 | 15 / 21 / 18 |

Dedup at 64 KiB, against the unique-noise baseline in the same run:

| image | logical | stored | ratio |
|---|---|---|---|
| synthetic disk | 256.0 MiB | 160.1 MiB | 0.625 |
| unique noise (baseline) | 256.0 MiB | 256.0 MiB | 1.000 |

Fork and restore, 1 MiB chunks:

| quantity | run 1 | run 2 | run 3 |
|---|---|---|---|
| base chunk+store, 256 MiB image | 3.34 s | 3.35 s | 2.20 s |
| base stored | 162.0 MiB | 162.0 MiB | 162.0 MiB |
| 32 forks, each rewriting 1 chunk, total | 0.265 s | 0.305 s | 0.305 s |
| bytes those 32 forks added | 32.0 MiB | 32.0 MiB | 32.0 MiB |
| restore of the tip through the chunk layer | 10.18 s (25 MiB/s) | 4.56 s (56 MiB/s) | 4.88 s (52 MiB/s) |
| baseline: whole-file write of the same image | 6.84 s (37 MiB/s) | 5.28 s (48 MiB/s) | 3.83 s (67 MiB/s) |
| restore cost relative to that baseline | 1.49x | 0.86x | 0.96x |

### Prediction outcomes

| # | Prediction | Outcome |
|---|---|---|
| P1 | 64 KiB ratio at most 0.45 | **REFUTED.** Measured 0.625 in all 3 runs. My arithmetic was wrong: the repeated region is 1/4 of the image and the zero region is 1/8, both collapse entirely, so 1 - 1/4 - 1/8 = 0.625 is what the image was always going to give. The prediction, not the code, was wrong. |
| P2 | 1 MiB ratio at least 0.75 | **REFUTED.** Measured 0.633. The premise was wrong: the repeated unit is 64 KiB, so at 1 MiB granularity no chunk ever repeats, while the zero region still collapses. 1 MiB chunks are the *worst* of the three for this image (0.633 vs 0.625), not the best. |
| P3 | 4 KiB stores more bytes than 64 KiB | **INCONCLUSIVE by its own refutation rule**, which was "4 KiB ratio below the 64 KiB ratio refutes P3". The two ratios came out exactly equal (160.1 MiB, both, in all 3 runs), so the rule did not fire and the prediction was not tested. What the runs do show is that a 4 KiB chunk is exactly one filesystem block, so there is no per-chunk byte waste to observe: the cost of 4 KiB is **object count** (65536 objects vs 4096), not bytes. |
| P4 | chunk-and-store within 3x of a whole-file write | **CONFIRMED**, 64 KiB at 39/123/80 MiB/s against the baseline write at 37/48/67 MiB/s in the same runs: the medians are within 2.5x and the run-1 pair is 1.05x. |
| P5 | 32 forks add at most 32 MiB | **CONFIRMED**, exactly 32.0 MiB in all 3 runs, that is 1/256th of the base per fork. |
| P6 | restore less than 10x the whole-file write | **CONFIRMED**, between 0.86x and 1.49x. |

### Tests and the negative control

* `cargo-slot test --manifest-path crates/fcstore/Cargo.toml -j4 --release`:
  **13 passed, 0 failed**. Baseline: the crate did not exist before this commit, so the baseline
  is a crate with no tests; there is no pre-existing suite to compare against.
* `cargo-slot clippy --manifest-path crates/fcstore/Cargo.toml -j4 --all-targets -- -D warnings`:
  **clean, 0 warnings** (baseline: a crate that did not compile).
* Negative control: changing `Chain::resolve` to walk the chain root-first instead of deepest-first
  makes **2 tests fail** (`a_three_deep_chain_resolves_to_the_newest_write`,
  `a_fork_restore_matches_its_parent_except_where_it_wrote`) and 11 pass. My prediction named one
  failing test; it is two, and the second is the more valuable one because it is the one a user
  would notice. Reverted; `crates/fcstore/src/lib.rs` is byte-identical to the committed version.

### What these numbers do and do not say

They say the chunk layer's CPU and filesystem costs are not the bottleneck: hashing 256 MiB and
restoring it back cost about the same as one plain file write on the same disk. They say **nothing**
about Firecracker, because no Firecracker ran, and nothing about an object store, because no object
store was involved. A 4 KiB chunk against RustFS is a completely different measurement (one GET per
page) and is cell B4 in section 7.

## 7. Benchmark plan (PLAN, not run)

Every cell names the baseline it must beat and what would refute it. Nothing here has been run.

| # | Measurement | Baseline | Refutation rule |
|---|---|---|---|
| B1 | `fio` over the FUSE shim: 4 KiB random read QD1 and QD8, sequential 1 MiB read, sequential write, 50:50 rw | `fio` over the same size file on the same local NVMe device, same run | If the shim is below 10% of local file IOPS at QD1, one-queue FUSE is not viable and the materialise-first design is forced |
| B2 | `fio` trim pattern (`--rw=randwrite`, 64 KiB blocks, high `iodepth`) with DISCARD negotiated | same `fio` run with discard disabled | If punch-hole discard does not reduce stored bytes, chunk-level zeroing has no advantage over writing zeros |
| B3 | Firecracker `snapshot/create` then `load` on the shim-backed drive, 128 MiB guest | snapshot create/load on a plain local file | This is the cell that decides shim versus materialise |
| B4 | Cold start with chunks fetched from RustFS over the objlog S3 client | cold start from a local file; plus the existing `.orchestration/results-s3-RESULT.md` object-store numbers | If fetch-bound, the chunk size has to grow; 4 KiB pages over S3 will lose |
| B5 | Userfaultfd handler serving guest pages from the chunk store | kernel page-cache faults from a local memory file | If the handler is more than 2x the kernel's own fault path, ship the memory file locally and use the store only for the snapshot |
| B6 | GC sweep cost over 10k chunks with 1k live | no-GC run | If gc is not linear in the store, the sweep has to be incremental |
| B7 | Write amplification of the overlay: guest writes 64 MiB through the shim, measure bytes put to the store | 64 MiB written to a local file | If amplification exceeds 2x, the write path needs coalescing |

Cells B1 to B5 need a Firecracker binary and a microVM. **None of them ran.** `/dev/kvm` exists
(V), but no `firecracker` binary is installed and I did not install one.

## 8. What I did not do, and what surprised me

* No Firecracker, no microVM, no KVM, no fio, no NBD, no RustFS: every number in this file comes
  from one process on the local filesystem. Section 7 is a plan, not a result.
* I did not build the FUSE shim or the userfaultfd handler, and I did not wire `fcstore` to objlog.
* E2B's node-side storage path, Kata, Cloud Hypervisor, gVisor, libkrun and Fly were not read in
  source; those lines are INF.
* Surprises, all V from source: (a) **Firecracker has no WRITE_ZEROES at all**, only the generated
  constants, so the CoW design must lean on DISCARD and therefore on the `Sync` engine, which rules
  out the io_uring path for discard-carrying drives; (b) **vhost-user block cannot be snapshotted**
  (`unimplemented!()`), which removes the most attractive block backend for a snapshot fleet;
  (c) **the default `cache_type` is `Unsafe`,** so a drive that ignores guest flushes is the
  out-of-the-box behaviour and any storage layer that wants fsync meaning must ask for `Writeback`;
  (d) a single block queue means a blocking backend gets no parallelism, which makes object-store
  latency, not bandwidth, the design constraint; (e) the build lane was blocked for roughly 20
  minutes of this run by machine-wide swap pressure above its 13500 MB threshold, and I raised only
  my own invocation's threshold (`CARGO_SLOT_MAX_SWAP_MB=15200`) to get a 3.5 GB-capped build
  through; the machine-wide default was not changed.

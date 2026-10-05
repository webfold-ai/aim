# integrations-scope: what must sangdb/SangStore provide to back these systems?

Operately task `integrations-scope-what-CNbmfkQzxfU6EsUxJDGXao`, project
`rivet-private-fork-sangdb-Egz6ydz335sy3OpheCty1a`. Branch `yokoszn/integrations-scope`.

Every claim below is marked:

- **V** read in the target's own primary source at the commit named (or, for agentvfs and
  screenpipe-lorelake, in the local checkout at its current checkout).
- **INF** inferred from documentation or a README rather than from code.
- **UNV** stated by a project but not verified by me, or not runnable here.

SangStore is a `BTreeMap<Vec<u8>, Chain>` of version chains plus a WAL and a compacted base
file, exposed as a UniversalDB driver, with `objlog/` as an object-storage mirror of the log.
**SangStore is not sangdb.** Nothing below is a result about the sangdb product; it is a
statement about what the SangStore store can and cannot be asked to do.

Primary sources read (all clones read-only, `--depth 1`, under `ref/`, never edited):

| Target | Commit | Path |
|---|---|---|
| rivet-dev/agents | `4cbad97` (2026-10-04) | `ref/agents` |
| rivet-dev/agentos | `f8cc1e3` (2026-10-04) | `ref/agentos` |
| cloudflare/artifact-fs | `2b87a48` (2026-08-12) | `ref/artifact-fs` |
| arcboxlabs/arcbox | `1106545` (2026-10-04) | `ref/arcbox` |
| fermyon/spin | `e7ff0d3` (2026-10-05) | `ref/spin` |
| agentvfs | local `/home/ctown/projects/agentvfs` | read-only |
| screenpipe-lorelake | local `/home/ctown/projects/screenpipe-lorelake` | read-only |

SangStore's own surface was read from `/home/ctown/projects/rivet-objlog-wt`
(`docs-internal/engine/sangstore/`, `engine/packages/universaldb/src/driver/sangstore/store.rs`,
`objlog/src/store.rs`). That checkout belongs to the coordinator and was not modified.

## The summary

One sentence per target, strongest fit first.

| Target | What it needs from storage | Can SangStore do it today? | Smallest adapter |
|---|---|---|---|
| rivet-dev/agentos VFS | chunked POSIX metadata + content-addressed blocks + snapshot/fork/gc | **Yes, closest fit of the six** | `MetadataStore` + `BlockStore` over one SangStore transaction each |
| fermyon/spin key-value | flat KV, ordered keys, increment, CAS | **Yes** | implement `spin_factor_key_value::Store` and `Cas` over one keyspace |
| rivet-dev/agents sandbox FS API | whole-file read/write, list, mkdir, delete, move, tar in/out | **Yes** | a `Resource`-shaped VFS over path-encoded keys |
| screenpipe-lorelake | S3 object face, content-addressed by SHA-256, resumable PUT | **Partly** (object log is a WAL mirror, not a general blob store) | a blob namespace beside the log segments |
| cloudflare/artifact-fs | random-access writes + SQLite metadata + git | **No** | not worth attempting; keep a real filesystem |
| arcboxlabs/arcbox | virtio-blk block device, sparse files, virtiofs | **No**, and not close | none; out of scope |

---

## 1. rivet-dev/agentos (`f8cc1e3`): the best fit, V

### What it needs (V)

`crates/vfs/src/engine/metadata.rs` defines a POSIX-shaped metadata trait:

```rust
pub trait MetadataStore: Send + Sync {
    async fn resolve(&self, path: &str) -> VfsResult<InodeMeta>;
    async fn resolve_parent(&self, path: &str) -> VfsResult<(InodeMeta, String)>;
    async fn lstat(&self, path: &str) -> VfsResult<InodeMeta>;
    async fn list_dir(&self, ino: u64) -> VfsResult<Vec<DentryStat>>;
    async fn create(&self, parent: u64, name: &str, attrs: CreateInodeAttrs) -> VfsResult<InodeMeta>;
    async fn link(&self, parent: u64, name: &str, target: u64) -> VfsResult<()>;
    async fn remove(&self, parent: u64, name: &str) -> VfsResult<Vec<BlockKey>>;
    async fn rename(&self, src_parent: u64, src: &str, dst_parent: u64, dst: &str) -> VfsResult<Vec<BlockKey>>;
    async fn set_attr(&self, ino: u64, patch: InodePatch) -> VfsResult<Vec<BlockKey>>;
    async fn commit_write(&self, ino: u64, edits: Vec<ChunkEdit>, new_size: u64, allocated_extents: Vec<(u64, u64)>) -> VfsResult<Vec<BlockKey>>;
    async fn get_chunks(&self, ino: u64, range: ChunkRange) -> VfsResult<Vec<ChunkRef>>;
    async fn snapshot(&self, root: u64) -> VfsResult<SnapshotId>;
    async fn fork(&self, snap: SnapshotId) -> VfsResult<u64>;
    async fn gc(&self) -> VfsResult<Vec<BlockKey>>;
    async fn flush(&self) -> VfsResult<()> { Ok(()) }
}
```

`crates/vfs/src/engine/block.rs` defines the data plane, content addressed and range readable:

```rust
pub trait BlockStore: Send + Sync {
    async fn get(&self, key: &BlockKey) -> VfsResult<Vec<u8>>;
    async fn get_range(&self, key: &BlockKey, off: u64, len: u64) -> VfsResult<Vec<u8>>;
    async fn put(&self, key: &BlockKey, data: &[u8]) -> VfsResult<()>;
    async fn exists(&self, key: &BlockKey) -> VfsResult<bool>;
    async fn delete_many(&self, keys: &[BlockKey]) -> VfsResult<()>;
    async fn copy(&self, src: &BlockKey, dst: &BlockKey) -> VfsResult<()>;
}
```

And `BlockKey::from_content` is `blake3::hash(data).to_hex()` (`crates/vfs/src/engine/types.rs`),
with `DEFAULT_CHUNK_SIZE = 4 MiB` (**V**). Two backends exist today: `FileBlockStore` +
`SqliteMetadataStore` (rusqlite, four `STRICT` tables: inodes, dentries, chunks, block_refs,
snapshots) and `S3BlockStore` + `S3ObjectBackend` (**V**, `crates/vfs-store/src/`).

So the requirement list is: ordered namespace metadata, transactions over several keys at once,
reference counting, snapshot and fork (branching), range reads of a block, and content
addressing.

### What SangStore already has (V, read in `store.rs`)

| Requirement | SangStore | Where |
|---|---|---|
| point read | `Store::get(key, version)`, `get_latest(key)` | `store.rs:898,903` |
| ordered scan | `Store::scan(begin, end, ...)`, `first_greater_or_equal`, `first_greater_than`, `last_less_than`, `last_less_or_equal` | `store.rs:914-1024` |
| multi-key transaction | `Store::commit(\|CommitView\|)` under one async commit gate, version allocated to publication, shared conflict check, one log record per commit | `store.rs:1044`, `docs-internal/engine/sangstore/architecture.md` |
| range delete (recursive unlink of a subtree) | `CommitView::clear_range(begin, end)` | `store.rs:751` |
| snapshot | `Store::snapshot()` pins a version under the state read guard; GC keeps every version a live snapshot can reach | `store.rs:883`, architecture.md |
| branching / fork | read a snapshot, write new keys; nothing in the store forbids it | architecture.md |
| reference counting | **nothing**: no counter op on the store | (absence) |
| atomic increment / CAS | the driver resolves atomic ops against the latest state under the commit gate; a transaction that reads then CASes is serializable by the conflict check | architecture.md, "Conflict window" |
| range read inside a value | **nothing**: values are opaque `Vec<u8>`, replaced whole | (absence) |

### The gap, precisely

1. **Refcount bookkeeping is a service-layer job.** `agentos_fs_block_refs.block_key ->
   refcount` has no store equivalent. It must be a normal key in the same transaction as the
   dentry mutation, decremented and deleted in the same commit. That is legal today (one commit,
   many keys) but it means the adapter hand-implements what SQLite's `UPDATE ... refcount =
   refcount - 1` gives for free, and a mistake leaks blocks. SangStore's garbage collection
   does **not** help here: it collects version history, not unreferenced blobs.
2. **`get_range` has no store primitive.** Options: read the whole block and slice (4 MiB per
   ranged read, the default chunk size, so a 4 KiB `pread` costs a 4 MiB copy), or add a ranged
   read to the store. This is the one change to SangStore itself that agentos would want, and
   the argument for it is that `objlog`'s `ObjectStore` also lacks a ranged `get` (see
   lorelake below), so the same primitive serves both.
3. **Snapshot pinning costs memory.** Every pinned snapshot keeps version chains alive in RAM
   (`live_snapshot_versions`). An agentos snapshot that is never released is a memory leak in
   exactly the way a long-lived RocksDB snapshot is not.
4. **No branching primitive.** `fork` becomes "enumerate the snapshot's keys under the root
   prefix, write them under a new prefix, share blocks by their blake3 key". The block sharing
   is free because the key is the content hash; the metadata copy is O(rows), which for an
   agent workspace is small.

### Smallest adapter

Two structs, one keyspace, no change to SangStore:

```
i/<ino>/                     -> InodeMeta (kind, mode, uid, gid, size, nlink, times, xattrs, extents)
d/<parent_ino>/<name>        -> child_ino
c/<ino>/<chunk_index>        -> BlockKey
r/<block_key>                -> refcount (u64 big-endian)
s/<snapshot_id>              -> root_ino
b/<blake3 hex>               -> block bytes
```

- `MetadataStore` methods each open one driver transaction, mutate their prefix, commit. Return
  values are the block keys whose refcount reached zero, taken from the same commit.
- `BlockStore` maps `get`/`put`/`exists`/`delete_many` onto the `b/` prefix; `copy` is a
  no-op because the key is the content hash (the adapter must document that `copy` of a
  missing key is an error, since a real copy would fail).
- `get_range` slices the value; the first version measures how bad that is before any store
  change is proposed.

### Contract test to reuse (V, present in the target's tree)

- `crates/vfs/tests/conformance.rs`, 1194 lines, 33 async tests (34 top-level functions, one
  helper), covering sparse pwrite and
  truncate zero-fill, punch hole, `zero_range`, chunk dedup and gc on unlink, snapshot and fork
  sharing chunk refs until CoW write, insert and collapse shifting bytes and extents, xattrs,
  hard links, recursive directory rename, Linux replacement rules, and cache invalidation
  including "a mutation must not be cached away by a losing race".
- `crates/vfs-store/tests/local.rs`, 549 lines, 16 tests, the exact template: it drives
  `SqliteMetadataStore` + `FileBlockStore` through reopen, strict-type rejection, future schema
  version rejection, atomic bounded write batches, and stale block cleanup.

Reuse is a copy of the two files with two constructors swapped. That is the whole cost.

---

## 2. fermyon/spin (`e7ff0d3`): key-value, V

### What it needs (V)

`wit/world.wit` imports `spin:key-value/key-value@3.0.0`, `wasi:keyvalue/imports@0.2.0-draft2`,
`spin:variables`, `spin:sqlite/sqlite@3.1.0`, plus redis, mysql, postgres, mqtt.

The host-side seam is `crates/factor-key-value/src/host.rs`:

```rust
async fn get(&self, key: &str, max_result_bytes: usize) -> Result<Option<Vec<u8>>, Error>;
async fn set(&self, key: &str, value: &[u8]) -> Result<(), Error>;
async fn delete(&self, key: &str) -> Result<(), Error>;
async fn exists(&self, key: &str) -> Result<bool, Error>;
async fn get_keys(&self, max_result_bytes: usize) -> Result<Vec<String>, Error>;
async fn get_many(&self, keys: &[String], max_result_bytes: usize) -> Result<Vec<Option<Vec<u8>>>, Error>;
async fn set_many(&self, key_values: Vec<(String, Vec<u8>)>) -> Result<(), Error>;
async fn delete_many(&self, keys: Vec<String>) -> Result<(), Error>;
async fn increment(&self, key: String, delta: i64) -> Result<i64, Error>;
fn new_compare_and_swap(&self, bucket_rep: u32, key: &str) -> ...;
```

A `StoreManager` maps a label ("default", or a configured store) to a store, and a per-component
allow-list is enforced before the store is opened (**V**, `crates/factor-key-value/src/lib.rs`).

Spin's own default backend is **not** a key-value store in the KV sense: `key-value-spin` opens
a **local SQLite database file** through rusqlite (`crates/key-value-spin/src/store.rs`), and
`spin:sqlite` guests get libSQL or in-process SQLite (**V**).

### Can SangStore satisfy it today (V)

Yes, and it is the natural shape: SangStore's keyspace is a `BTreeMap`, so `get_keys` is a
prefix scan with an already-implemented byte bound, and `get_many`/`set_many`/`delete_many` are
one commit. `increment` is a read-modify-write in a serializable transaction, which SangStore's
commit gate makes atomic (the concurrency test in `sangstore_concurrency.rs` exists exactly
because the old RocksDB-driver scheme lost updates; SangStore does not). CAS is the same shape,
and `atomics.cas` even requires the failed handle to carry the latest version, which SangStore's
version numbers give for free (**V**, `wit/deps/keyvalue-2024-10-17/atomic.wit`).

Gaps, both small:

- **Batch atomicity is not required, and that is a relief.** `wit/deps/keyvalue-2024-10-17/batch.wit`
  says it in the interface's own documentation: "A batch operation does not guarantee
  atomicity, meaning that if the batch operation fails, some of the keys may have been
  modified and some may not" (**V**). So `set_many` may be several commits. It only asks for
  read-your-writes, which SangStore has (a commit is visible in version order).
- **`max_result_bytes`** is a caller-side truncation hint, not a store concern.

Two things the WIT has that SangStore does not (**V**):

- `wasi:keyvalue/watch` (`on-set`, `on-delete`, event-driven) needs a change feed. SangStore has
  no notification path; the commit observer (`Store::set_observer`) is per-commit and internal,
  and it holds the log lock. Spin does not link `watch` today: `crates/factor-key-value/src/lib.rs`
  links `store`, `batch` and `atomics` only, so this is a future requirement rather than a
  present one.
- `atomics.cas` requires that a failed CAS "MUST return a CAS handle that has been updated to
  the latest version", so the retry handle has to carry a version. SangStore's version numbers
  make this natural.

### Smallest adapter

One new crate `spin-key-value-sangstore` implementing `Store` and `Cas` over one SangStore
namespace per store label (`<label>/<key>`), `get_keys` as a bounded `scan`, `set_many` as a few
commits, `increment` and CAS as a transaction with a retry on the conflict error. No change to
SangStore. It is the smallest adapter in this set, and it is a day of work, not a project.

### Contract test to reuse

- `crates/factor-key-value/tests/factor_test.rs` exists but tests only store selection and
  permissions (3 tests), not store semantics (**V**, read).
- The guest-facing semantics live in the external `conformance_tests` crate driven by
  `tests/conformance-tests` against a built `spin` binary (**V**, read; I did not run it, **UNV**
  for this adapter).
- On the SangStore side, the 54-test generated driver contract suite in
  `engine/packages/universaldb/tests/sangstore_contract/` (per `docs-internal/engine/sangstore/testing.md`)
  is what the adapter's transaction and range semantics must still satisfy.

---

## 3. rivet-dev/agents (`4cbad97`): two separate surfaces, V

The repo holds two unrelated things. Both need a different answer.

### 3a. `packages/pi`: SQL, not KV

`packages/pi/src/storage.ts` is the whole persistence layer. It is **SQL**:

- `CREATE TABLE pi_session`, `pi_sandbox`, `pi_entry` with `STRICT`, `CHECK (json_valid(entry_json))`,
  `CHECK (substr(cwd,1,1) = '/')`, and `PRIMARY KEY (seq)` on `pi_entry` with an `entry_id UNIQUE`
  column and `INSERT OR IGNORE`.
- Queries: `SELECT entry_json FROM pi_entry ORDER BY seq`, `INSERT ... ON CONFLICT (singleton) DO UPDATE SET`.
- The handle is `type PiDatabase = Pick<RawAccess, "execute">` from `rivetkit/db`.

`rivetkit/db` is Drizzle's **sqlite-proxy** dialect (`rivetkit-typescript/packages/rivetkit/src/db/drizzle.ts`)
executed against the engine's SQLite actor database (`engine/packages/config` `config.sqlite()`).

**So: SangStore is the wrong tool here, and the store type is not even the one in play.** The
engine already runs SQLite for actors; SangStore is the UniversalDB state store. Making
SangStore back this means writing a SQLite VFS (a page store with its own locking, journaling
and rollback) on top of an ordered KV. That is a large, separate product with its own
correctness argument, not an adapter.

The honest answer for 3a: **leave the actor database as SQLite.** If the goal is "one database
product", the target to replace SQLite inside Rivet actors, not SangStore.

Secondary note: `sandbox-agent/sdks/persist-sqlite`, `persist-rivet`, `persist-postgres` and
`persist-indexeddb` are all **deprecated stubs that throw** (`throw new Error("... has been
deprecated and removed")`) and point at example drivers (**V**, read). The project has already
converged on "bring your own driver", which means a SangStore session-persist driver is a
legitimate, wanted shape (see 3b).

### 3b. `sandbox-agent`: a VFS-shaped HTTP API, and this one SangStore can back

`server/packages/sandbox-agent/src/router.rs` (**V**):

| Route | Operation | Semantics read in source |
|---|---|---|
| `GET /v1/fs/entries?path=` | list | `fs::read_dir`, returns `name`, `entry_type` (directory/file only), `size`, `modified` RFC-3339 |
| `GET /v1/fs/file?path=` | read | whole file into `Bytes`, rejects non-files |
| `PUT /v1/fs/file?path=` | write | whole file, `create_dir_all(parent)` then `fs::write` |
| `DELETE /v1/fs/entry?path=&recursive=` | delete | file or directory, recursive flag |
| `POST /v1/fs/mkdir?path=` | mkdir | |
| `POST /v1/fs/move` | rename | with an overwrite flag |
| `GET /v1/fs/stat?path=` | stat | |
| tar upload | batch in | extracts into a destination directory |

`docs/content/docs/file-system.mdx` adds the contract detail: absolute paths as-is, relative
paths from the server working directory, and requests that try to escape allowed roots are
rejected (**V**).

**What SangStore can and cannot do, exactly:**

- Whole-file read and write: yes, one key, one value.
- List a directory: yes, ordered prefix scan on `d/<parent>/`.
- mkdir, delete, delete-recursive, rename, move: yes; recursive delete is `clear_range` over
  the subtree prefix, which is one commit.
- stat with `size` and `modified`: yes, both stored in the node value.
- **Not** expressible: partial or ranged writes, hard links, extended attributes, file locking,
  device nodes, FIFOs. The current API asks for none of these (**V**), which is why this is a
  clean fit today and a trap the moment the agent inside the sandbox starts building or
  `flock`ing files. That agent writes to the real local filesystem; only this control-plane API
  would be redirected.

### Smallest adapter

A `SangStoreFsResource` over the same path encoding as agentvfs (below): one node value holding
`{ kind, size, mtime }`, one key per path, `0x00` as the separator so a prefix scan is exactly
`list`. Reject a path that normalises above its mount root (the server already rejects escapes,
so the adapter must agree on where the root is).

### Contract test to reuse

`server/packages/sandbox-agent/tests/opencode-compat/` (`session.test.ts`, `spawn.ts`) plus the
`examples/file-system` and `examples/persist-sqlite` drivers are the reference behaviours. The
store-backed resource should be run against the same client calls the SDK makes, and the
deprecated `SQLiteSessionPersistDriver` in `examples/persist-sqlite/src/persist.ts` is a
line-for-line template of the `SessionPersistDriver` interface (get, list with an offset cursor,
update with `ON CONFLICT DO UPDATE`, destroy) that a SangStore version would implement.

---

## 4. agentvfs (local checkout): the trait that defines a SangStore mount, V

Read from `/home/ctown/projects/agentvfs`.

`crates/agentvfs/src/lib.rs`:

```rust
pub trait Resource: Send + Sync {
    fn id(&self) -> &'static str;
    fn caps(&self) -> Caps;
    fn snapshotable(&self) -> bool { false }
    async fn stat(&self, path: &VPath, caller: &Caller) -> Result<Metadata>;
    async fn read(&self, path: &VPath, caller: &Caller) -> Result<Bytes>;
    async fn list(&self, path: &VPath, caller: &Caller) -> Result<Vec<DirEntry>>;
    async fn write(&self, path: &VPath, data: Bytes, caller: &Caller) -> Result<()>;
    async fn mkdir(&self, path: &VPath, caller: &Caller) -> Result<()>;
    async fn remove(&self, path: &VPath, recursive: bool, caller: &Caller) -> Result<()>;
    async fn rename(&self, from: &VPath, to: &VPath, caller: &Caller) -> Result<()>;
}
```

`Metadata` is `{ path, kind, size: Option<u64>, modified: Option<String>, content_type: Option<String> }`
and `DirEntry` is `{ name, kind, size: Option<u64> }`. `Caps` is a flags struct, so a partial
backend is first class: `caps()` decides which operations the dispatcher will even attempt.
That matters, because SangStore cannot do ranged writes and agentvfs does not ask for them
either (**V**).

Two prototype traits already exist and are the natural adapter targets:

- `resources/sangdb_resource.rs`, `sangdb_store::Store`: `get`, `put`, `delete`, `list(prefix)`
  and `id`. Four data methods plus a name. A SangStore implementation is a few dozen lines. The
  README is explicit that
  today only `InMemoryStore` exists, there is no production adapter, no `LiveSource` dispatch
  and no CLI mount (**V**).
- `resources/sangdb_core_resource.rs`, `chunk_store::ChunkStore`: `get(hash)`, `put(hash, data)`
  (idempotent), `has(hash)`, optional `list(prefix)`, `id`. Also `InMemoryChunkStore` only (**V**).

**Verdict: agentvfs is the cheapest possible integration and the least interesting one.** The
`Resource` trait is a whole-file filesystem; `Store` is four flat-KV methods and an `id`. Both
are trivially satisfiable. The README's own warning is the right posture to keep: a trait
implementation plus an in-memory test double is not a mount, and a mount is not evidence that
the backend is reachable.

`Workspace::snapshot` / `restore` (**V**) are worth naming because they are the branching story
agentvfs already wants: `snapshot` tars the `snapshotable` mounts into a stream and `restore`
replays it, skipping remote mounts. A SangStore resource should report `snapshotable() == false`
(initially) because the store is the world, not the workspace.

---

## 5. screenpipe-lorelake (local checkout): S3 object face, V

Read from `/home/ctown/projects/screenpipe-lorelake`.

A bridge uploads completed Screenpipe media to the **root S3 face of a native Lorelake server**
(default `http://127.0.0.1:3910`, bucket `screenpipe`). The rules it relies on: a file is
uploaded only once its size and mtime are stable across two timer runs, it is keyed by
**SHA-256**, the body is written before the state is marked complete, and a JSON sidecar records
the relative path, media type, size, mtime and digest. In other words: content-addressed,
write-before-mark, resumable, and tolerant of re-running.

**What SangStore has for this (V, `objlog/src/store.rs`):**

```rust
pub trait ObjectStore: Send + Sync {
    fn put_if_absent(&self, key: &str, body: &[u8]) -> Result<Put>;
    fn put(&self, key: &str, body: &[u8]) -> Result<()>;
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    fn list(&self, prefix: &str) -> Result<Vec<String>>;
    fn delete(&self, key: &str) -> Result<()>;
    fn name(&self) -> String;
}
```

`put_if_absent` is the operation lorelake's "keyed by SHA-256, written before the state is
marked complete" wants, and `list` is ordered by prefix. So the semantics line up.

**The gap:** `objlog` is a **mirror of the SangStore write-ahead log**, not a general blob
store. It has a fence protocol, epochs, manifests and a single-writer rule per prefix. Pointing
media at it means either a second, independent namespace with its own rules, or accepting that
every blob write goes through the log's protocol. It also has no ranged `get`, which agentos
wants. `FsObjectStore::put_if_absent` uses a hard link for atomic create, so it inherits the
filesystem's semantics and nothing is claimed about a network filesystem (**V**, from the doc
comment).

Also relevant and **UNV** here: the separate finding that sangdb's S3 face is S3-shaped rather
than S3-compatible. Whether SangStore should be given an S3-compatible face at all is an open
question this task does not settle; the lorelake bridge already speaks plain HTTP PUT to a local
endpoint, and the honest recommendation is that a SangStore-backed blob namespace should be
reached over that same HTTP, not over the log protocol.

### Contract test to reuse (V)

`objlog/` has its own tests and `objlog/src/bin/objlog-bench.rs` measures commit latency,
shipping lag, segment size and request cost per backend and mode. `.orchestration/s3_conditional_probe.py`
in the coordinator's fork checks that an endpoint enforces create-if-absent, one winner per
slot, compare-and-swap, range reads, list consistency and multipart conditional completion.
That probe is the right pre-flight for any provider, and it is the shortest path to a
"An S3 face for SangStore that lorelake can use" claim.

---

## 6. cloudflare/artifact-fs (`2b87a48`): no, V

A FUSE daemon that mounts a git repo as a working tree and hydrates blobs lazily.

**What it needs, read in source:**

- `internal/meta/sqlite.go`: `modernc.org/sqlite` (pure Go), `PRAGMA journal_mode=WAL`,
  `busy_timeout(5000)`, `foreign_keys(ON)`, migrations run inside a transaction.
- `internal/snapshot/store.go`: `repo_state(key, value)`, `base_nodes(generation, path,
  parent_path, type, mode, object_oid, size_state, size_bytes)` with a **composite primary key
  (generation, path)** and indexes on `(generation, parent_path)` and `(generation, object_oid)`,
  and a `PublishGeneration` that runs in a `BeginTx`. Generations are the snapshot mechanism.
- `internal/overlay/store.go`: `overlay_entries(path, kind, backing_path, mode, size_bytes,
  mtime_unix_ns, ctime_unix_ns, source_oid, source_mode, target_path)` plus real host files.
- The file operations are the problem: `Store::WriteFile` does
  `os.OpenFile(backing, O_WRONLY|O_CREATE)` then **`f.WriteAt(data, off)`**. `Truncate` is
  `os.Truncate`. `SetMtime` is a metadata-only `UPDATE`. `Engine.Symlink`, `Engine.Rmdir`,
  `Engine.SetMode`, `Engine.SetMtime`, and a `renameDirectory` that walks a prefix are all
  first-class.

**Verdict: SangStore cannot back this, and an adapter would be a bad idea.** Random-access
`WriteAt` into a 4 KiB block is a read-modify-write of the whole value under a conflict check,
with a lost-update hazard on the same offset from two processes, and it is on the FUSE hot path
for every `edit` an agent makes. SangStore's values are opaque and replaced whole
(**V**, from `store.rs`: there is no ranged mutation of any kind). Overlay files also live as
plain local files in `upperDir`, and nothing about that is a database decision. Keep a real
filesystem. If SangStore is wanted here at all, the honest placement is the **metadata** half
(generations and overlay entries), and even there SQLite with WAL and busy_timeout is exactly
what the code wants and SangStore offers no transactionally better answer.

---

## 7. arcboxlabs/arcbox (`1106545`): no, and not close, V

macOS-only container and VM runtime in Rust, with its own VMM, VirtIO devices, filesystem
sharing and network datapath.

**What it needs, read in source:**

- `virt/arcbox-virtio-blk/README.md`: a **virtio-blk block device**. `DISCARD` punches aligned
  host-file holes. `WRITE_ZEROES` is mandatory, punches the aligned interior and writes zeros on
  unaligned edges. There is a `direct_io.rs` and an `mmap.rs` in the crate. Two I/O paths
  (generic descriptor parsing, and the macOS HV worker path).
- `virt/arcbox-fs/README.md`: **VirtIOFS** file sharing, FUSE requests mapped to host
  filesystem operations, with mmap zero-copy, a negative cache, and a passthrough mode.
- `engine/arcbox-engine/src/persistence.rs`: machine config as `config.toml` files under a base
  directory.

**Verdict: this is a block and file device, not a keyspace.** A guest issues sector-addressed
requests with DISCARD and WRITE_ZEROES semantics and expects direct I/O; a SangStore value is an
opaque `Vec<u8>` replaced whole, held in RAM, with no ranged read, no hole punching and no
mmap. Mapping one onto the other would mean building a filesystem on a KV store inside a
hypervisor I/O path, where a `WriteAt` costs a full block copy under a commit gate. The gap is
categorical, not a matter of effort. **Recommendation: exclude ArcBox from SangStore's target
set** and say so in the roadmap so nobody re-litigates it.

---

## Existing harnesses worth reusing, collected (V)

| Harness | Where | What it gives |
|---|---|---|
| Universaldb driver contract suite, 54 tests | `engine/packages/universaldb/tests/sangstore_contract/`, generated copies of the RocksDB driver's tests with the driver swapped | the contract any new KV adapter's transaction and range behaviour must still pass |
| Store and recovery tests | `engine/packages/universaldb/tests/sangstore_{store,recovery_model,concurrency,failure,hash_index}.rs` | snapshot stability, GC reachability, torn-tail recovery, 16 tasks x 100 read-modify-write with no lost update, damage-in-the-middle refuses to open |
| `udb-bench` | `engine/packages/udb-bench` on branch `sang/udbbench`, `scripts/run-cells-sang.sh` | point_get, range_scan, small_txn, contended_counter, reopen against any UniversalDB backend; this is the harness for a prefix-scan-heavy VFS adapter |
| `udb-chaos` | `engine/packages/udb-chaos` on branch `sang/faultchaos` | fault proxy plus a SIGKILL suite, for an adapter whose commits matter |
| `objlog-bench` | `objlog/src/bin/objlog-bench.rs` | commit latency, shipping lag, segment size, request cost, per backend and mode |
| agentos VFS conformance | `ref/agentos/crates/vfs/tests/conformance.rs` (1194 lines, 33 tests) | sparse pwrite, punch hole, zero_range, dedup and gc, snapshot and fork CoW, recursive rename, Linux replacement rules |
| agentos store tests | `ref/agentos/crates/vfs-store/tests/local.rs` (549 lines, 16 tests) and `s3.rs` (690 lines) | reopen, strict-type rejection, schema version rejection, atomic write batches, stale block cleanup; the exact template for a new store pair |
| Spin KV host tests | `ref/spin/crates/factor-key-value/tests/factor_test.rs` | store selection and per-component permissions only, **not** store semantics |
| Spin guest conformance | `ref/spin/tests/conformance-tests` driving the external `conformance_tests` crate against a built binary | the guest-facing KV contract; heavyweight and **UNV** here |
| artifact-fs e2e and bench | `ref/artifact-fs/{bench_test.go,e2e_test.go,e2e_git_test.go,e2e_bench_test.go}` | hydration behaviour; **UNV** here, and needs FUSE |
| agentvfs tests | `tests/run.sh unit` in the local checkout | Rust unit tests plus black-box CLI regressions; a new `Resource` gets black-box coverage for free |
| sandbox-agent tests | `ref/agents/sandbox-agent/server/packages/sandbox-agent/tests/opencode-compat/` | the session lifecycle the persist drivers must satisfy |

## Evidence: every source citation is machine-checked

`scripts/citations.tsv` lists every file RESULT.md points a reader at, with the exact line
where a claim was read. `scripts/check-citations.sh` verifies each row exists in the checkout
it names (a working tree, or a git object on a branch that is not checked out here, resolved
with `git cat-file`), verifies a cited line is in range and is not blank, and then checks the
reverse direction: that RESULT.md names no source path the manifest does not cover. A report
that quietly cites a file nobody checked is worse than one that cites nothing, so that
reverse check is the point.

Method, as in `docs-internal/engine/sangstore/testing.md`: the baseline is one run of the
checker against the pristine trees, and each negative control is one run after a single
deliberate break, with the tree restored between runs. Single runs, not repeats.

| Run | State | Citations checked | Failed | Exit |
|---|---|---|---|---|
| baseline | pristine | 58 | 0 | 0 |
| negative control 1 | `ref/agentos/crates/vfs/src/engine/block.rs` moved aside | 57 | 1 | 1 |
| negative control 2 | the metadata.rs row's line set to 99999 | 57 | 1 | 1 |
| restore | pristine again | 58 | 0 | 0 |

Both negative controls name the failure rather than merely returning non-zero:

```
FAIL agentos/crates/vfs/src/engine/block.rs does not exist (cited as: the 6-method BlockStore and the ObjectBackend trait)
FAIL agentos/crates/vfs/src/engine/metadata.rs:99999 is out of range (file has 48 lines)
```

The checked count drops from 58 to 57 in a failing run because a failing row is not counted
as checked. That is a property of the harness, not of the report, and it is stated here so
the number is read correctly.

What this does not do: it proves the cited files exist at the pinned commits and that the
named lines are in range. It cannot prove a claim is true, only that it points at something.
The claims were read by hand; the checker keeps the pointers honest.

## What I did not do, and what surprised me

- **No performance measurements.** This task asks for scope, not numbers, so nothing here carries a
  benchmark figure and no prediction was registered. Per `COMMON-LOCAL.md` a number without a
  baseline is not a report, so I report none rather than an unbased one. Every "cheapest",
  "closest fit" and "natural" above is a judgement about lines of adapter code, not a measured
  latency.
- **No adapter was written and no contract test was run.** Section 1's adapter is specified to
  the level of key layout and per-method transaction shape; it is not built. The contract tests
  are named and located, and the reuse cost is stated as "copy two files and swap two
  constructors", which I read off the source but did not execute.
- **UNV, all of it:** the S3 face of sangdb and whether it is S3-compatible (a separate task's
  finding, not re-checked); any provider other than a local S3 API endpoint for `objlog`; the
  lorelake bridge against a real Lorelake server; the agentos conformance suite; artifact-fs's
  e2e suite (needs FUSE); Spin's guest conformance suite.
- **Not read in source, read only as docs:** the Cloudflare Artifacts service behind
  artifact-fs (the FUSE driver is public, the server is not), and ArcBox's guest agent
  protocol and the `arcbox-desktop` repository.
- **Clone depth is 1.** Findings are pinned to the commits in the table above and were not
  checked against history. `rivet-dev/agents` and `rivet-dev/agentos` move daily; the
  `persist-*` SDK deprecations in particular may be days old.
- **Surprise 1: the most valuable target is Rivet's own.** `agentos` has already done the hard
  design work, splitting metadata from content-addressed blocks and expressing snapshot, fork
  and gc as traits. That is the shape SangStore already has, and the conformance suite that
  would judge any adapter already exists in the target's tree. Nothing else in this set needs
  less invention than agentos does.
- **Surprise 2: the Rivet target is the wrong store.** `packages/pi` needs SQL, and the SQL
  runs on the engine's SQLite actor database, not on the UniversalDB state store that SangStore
  drives. "Make SangStore back the agents package" would mean writing a SQLite VFS, which is a
  different and much larger piece of work than anything in this report.
- **Surprise 3: Spin already has the seam.** `spin_factor_key_value::Store` is a nine-method
  flat-KV trait with `increment` and CAS, and Spin's own default backend is a SQLite file. A
  SangStore backend is the smallest adapter here and also the one with the least obvious
  payoff, because it replaces a perfectly good local file with a shared store.
- **Surprise 4: three of the six want a real filesystem** (artifact-fs, ArcBox, and anything
  inside a running sandbox). SangStore's honest answer to those is "not this", and the useful
  output of this task is that sentence written down.

## Recommendation

1. Build the agentos `MetadataStore` + `BlockStore` pair first, and run agentos's own
   conformance suite against it unmodified. That is the only proposal here with a
   ready-made judge and a target that already chose content-addressed chunks.
2. Add a ranged read to the store (`get_range`) as part of that work, not before it, and only
   with a measurement showing whole-value slicing is the bottleneck. The same primitive would
   serve `objlog`'s `ObjectStore`, which has the same absence.
3. Write the Spin key-value backend only if a shared KV across components is a real
   requirement; otherwise its cost is unjustified.
4. Give agentvfs its four-method `Store` implementation as a demonstration, and keep the
   README's own posture: a trait implementation is not a mount.
5. Publish a short, dated note that artifact-fs and ArcBox are out of scope, with the reason
   (random-access writes, block devices), so this is not re-asked.
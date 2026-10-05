//! SUBSET CRATE - Rivet fork task `s3` (2026-10-04).
//!
//! `sangdb-core` cannot be built on this box: its git dependencies (`bedrock-http`,
//! `bedrock-transport`, `hashtrinity`) are private repos under the Ptyktos org and the fetch
//! fails with "failed to authenticate when downloading repository". To still MEASURE the S3 face
//! instead of only reading it, this crate lifts VERBATIM the exact line ranges of
//! `sangdb-core/src/lib.rs` the face is built on - `Log` (119-235), `Versioned` (1048-1153),
//! `find_boundaries`/`ChunkStore`/`Version`/`Note`/`LogEntry`/`Lorelake` (2933-4237) - plus the untouched
//! `ontology_types.rs`, `partition.rs`, `http::json_escape` and `s3.rs` modules. The line numbers
//! are recorded so the lift can be diffed against the source.
//!
//! The only non-verbatim part is `bedrock_http`, a purpose-written STUB of the private crate
//! covering exactly the API `s3.rs` uses. Nothing in the S3 face's own logic is touched.
#![allow(dead_code, unused_imports)]

use hashtrinity::codec;
use hashtrinity::{Coord, Table};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

/// sangdb-core/src/lib.rs:241 - verbatim (`Store` IS `hashtrinity::Table`; the row face has no
/// separate engine).
pub use hashtrinity::Table as Store;

pub mod ontology_types;
pub mod partition;
pub mod s3;

/// sangdb-core/src/http.rs:118-131 - verbatim (`json_escape`); s3.rs calls it as
/// `crate::http::json_escape`, so it keeps its module path.
pub mod http {
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
}
/// An append-only log — the shared stream every [`ConsumerGroup`] reads independently. No broker,
/// no coordinator: `Log` only ever grows; a group's read position lives entirely in the group.
#[derive(Default, Clone)]
pub struct Log<T> {
    records: Vec<T>,
}

impl<T> Log<T> {
    #[must_use]
    pub fn new() -> Self {
        Log { records: Vec::new() }
    }

    pub fn push(&mut self, record: T) {
        self.records.push(record);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The record at `index` — a positioned read of the ledger (read each flaw at its own
    /// coordinates), e.g. the NDJSON dump face a server mounts on top.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&T> {
        self.records.get(index)
    }

    /// The whole ledger as one slice — the handoff to the COLUMN face.
    ///
    /// A `Log` is the append (STREAM) face: one flaw at a time, O(1) per push. Reading it as a
    /// column is a different frequency, and `codec::web`'s packer takes `&[T]`, so this is the
    /// seam between the two. Nothing is copied; a caller that wants the packed form calls
    /// `collapse_pack` on the result.
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.records
    }
}

/// A poison-detection rule over one record (`UniversalThreat.Law.valid`, read at the stream): a
/// record failing this predicate is friction, not silently accepted
/// (`StreamGroups.poison_is_friction`). Any `Fn(&T) -> bool` is one — no bespoke trait impl needed
/// to write a validity check.
pub trait Law<T> {
    fn valid(&self, record: &T) -> bool;
}

impl<T, F: Fn(&T) -> bool> Law<T> for F {
    fn valid(&self, record: &T) -> bool {
        self(record)
    }
}

/// The result of one [`ConsumerGroup::poll`] — valid and poison records, split, never silently
/// merged.
pub struct Polled<'a, T> {
    pub valid: Vec<&'a T>,
    pub poison: Vec<&'a T>,
}

/// One consumer group's read of a [`Log`]: its own offset, moved only by its own `poll`.
/// **Isolation IS sovereignty** (`StreamGroups.group_isolated`): a group's next state is a pure
/// function of `(its own offset, the log's current content)` — no other group's poll, failure, or
/// even existence can move it, because nothing here ever reads or writes another group's offset.
pub struct ConsumerGroup {
    offset: usize,
}

impl ConsumerGroup {
    #[must_use]
    pub fn new() -> Self {
        ConsumerGroup { offset: 0 }
    }

    #[must_use]
    pub fn at(offset: usize) -> Self {
        ConsumerGroup { offset }
    }

    #[must_use]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Read every record since this group's own offset, splitting valid from poison under `law`
    /// (`StreamGroups.poison_is_friction`), and advance this group's offset past everything just
    /// read — a poison record is still consumed (flagged, not left to be re-read forever), never
    /// silently dropped either (it comes back in `poison`, the caller decides what to do with it).
    pub fn poll<'a, T>(&mut self, log: &'a Log<T>, law: &impl Law<T>) -> Polled<'a, T> {
        let new = &log.records[self.offset..];
        let mut valid = Vec::new();
        let mut poison = Vec::new();
        for record in new {
            if law.valid(record) {
                valid.push(record);
            } else {
                poison.push(record);
            }
        }
        self.offset = log.records.len();
        Polled { valid, poison }
    }
}

impl Default for ConsumerGroup {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Versioned<T> {
    current: Arc<Mutex<Arc<T>>>,
    // Orders writers so two concurrent `write()` calls can't both clone the same base and have
    // the second one clobber the first's mutation on publish — readers never take this lock.
    serialize: Arc<Mutex<()>>,
}

impl<T> Clone for Versioned<T> {
    fn clone(&self) -> Self {
        Versioned { current: Arc::clone(&self.current), serialize: Arc::clone(&self.serialize) }
    }
}

impl<T: Clone> Versioned<T> {
    pub fn new(value: T) -> Self {
        Versioned { current: Arc::new(Mutex::new(Arc::new(value))), serialize: Arc::new(Mutex::new(())) }
    }

    /// Pin the current snapshot: an `Arc` clone taken under the lock and released immediately —
    /// the ENTIRE lock-held window is O(1), never proportional to how much of `T` the caller then
    /// reads. Read every field of the returned `Arc<T>` afterward with no synchronization; it is a
    /// private, immutable view that no writer can ever mutate in place.
    pub async fn pin(&self) -> Arc<T> {
        Arc::clone(&*self.current.lock().await)
    }

    /// Publish a mutation as a new version. `mutate` runs against a private clone of the pinned
    /// snapshot with **no lock held** (the expensive part — cloning `T` and applying the edit —
    /// never blocks a concurrent `pin()`); only the pointer read at the start and the pointer
    /// write at the end are locked, both O(1).
    pub async fn write<R>(&self, mutate: impl FnOnce(&mut T) -> R) -> R {
        // EXPERIMENT (Rivet fork task s3, RESULT.md section 17). Section 16 attributed the face's
        // throughput plateau to this lock INFERRED, from the shape of a curve. This feature removes
        // exactly this one line so the attribution can be tested by intervention instead.
        //
        // The face's seven handlers are untouched and still byte-identical to sangdb-core; nothing
        // in `s3.rs` changes. Only the synchronisation primitive differs.
        //
        // This is NOT a proposed configuration. Removing writer ordering reintroduces the lost
        // update the lock exists to prevent -- two writers clone the same base and the second
        // publish silently discards the first. Section 17 demonstrates exactly that, by running
        // sangdb's own lost-update test against this build and watching it fail.
        #[cfg(not(feature = "no-writer-serialize"))]
        let _serialize = self.serialize.lock().await; // orders writers only; readers never wait here
        let snapshot = self.pin().await;
        let mut next = (*snapshot).clone();
        let result = mutate(&mut next);
        *self.current.lock().await = Arc::new(next);
        result
    }
}

#[cfg(test)]
mod versioned_tests {
    use super::Versioned;

    #[tokio::test]
    async fn a_pinned_snapshot_is_unaffected_by_a_write_that_happens_after_pinning() {
        let v = Versioned::new(vec![1, 2, 3]);
        let pinned = v.pin().await;
        v.write(|data| data.push(4)).await;
        // the writer's mutation is real and visible to a FRESH pin...
        assert_eq!(*v.pin().await, vec![1, 2, 3, 4]);
        // ...but the snapshot pinned BEFORE the write still reads the old state, untouched.
        assert_eq!(*pinned, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn write_never_loses_a_concurrent_writers_update_across_many_interleavings() {
        // `serialize` exists to stop two `write()` calls from both cloning the same base and one
        // clobbering the other on publish. Hammer it concurrently and check nothing was dropped.
        let v = Versioned::new(0i64);
        let mut tasks = Vec::new();
        for _ in 0..50 {
            let v = v.clone();
            tasks.push(tokio::spawn(async move {
                v.write(|n| *n += 1).await;
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(*v.pin().await, 50, "every writer's increment must land, none silently dropped");
    }

    /// The literal "never blocks on a concurrent writer" claim, demonstrated with real wall-clock
    /// concurrency rather than asserted: a writer's `mutate` closure sleeps for 200ms (standing in
    /// for something genuinely slow, e.g. lorelake chunking a large object) — that sleep happens
    /// with NO lock held on the shared pointer (see `write`'s doc), so a `pin()` racing it must
    /// return almost immediately, not after the writer finishes.
    #[tokio::test]
    async fn pin_never_waits_on_a_slow_concurrent_write() {
        use std::time::{Duration, Instant};

        let v = Versioned::new(0i64);
        let writer_v = v.clone();
        let writer = tokio::spawn(async move {
            writer_v
                .write(|n| {
                    std::thread::sleep(Duration::from_millis(200));
                    *n += 1;
                })
                .await;
        });
        // Give the writer time to actually enter its slow section before we race it.
        tokio::time::sleep(Duration::from_millis(30)).await;

        let start = Instant::now();
        let _ = v.pin().await;
        let elapsed = start.elapsed();

        writer.await.unwrap();
        assert!(
            elapsed < Duration::from_millis(100),
            "pin() took {elapsed:?} — it must not wait behind a concurrent write's slow mutation"
        );
    }
}

use crate::partition::{Op, PartitionStats};
use hashtrinity::crypto::{blake3, to_hex};
use std::future::Future;
use std::sync::OnceLock;


// ── content-defined chunking ────────────────────────────────────────────────────────────────────

/// A fixed, arbitrary-but-consistent 256-entry mixing table (splitmix64-derived) for the gear
/// hash below — this needs good bit distribution, not cryptographic randomness, so a deterministic
/// generator is exactly as sound as a literal table and doesn't need one hand-copied in.
fn gear_table() -> &'static [u64; 256] {
    static TABLE: OnceLock<[u64; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u64; 256];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for slot in &mut t {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            *slot = z;
        }
        t
    })
}

/// Content-defined chunk boundaries (gear-hash / FastCDC-style): a boundary falls where the
/// rolling hash's low bits are zero, bounded by `[min_size, max_size]` — a content-DEPENDENT
/// position, not a fixed offset, so inserting or deleting bytes anywhere in `data` re-draws only
/// the boundaries touching that edit.
#[must_use]
pub fn find_boundaries(data: &[u8], min_size: usize, avg_size: usize, max_size: usize) -> Vec<usize> {
    if data.is_empty() {
        return vec![];
    }
    let table = gear_table();
    let mask = avg_size.next_power_of_two() as u64 - 1;
    let mut boundaries = Vec::new();
    let mut start = 0usize;
    let mut h: u64 = 0;
    for (i, &byte) in data.iter().enumerate() {
        h = h.wrapping_shl(1).wrapping_add(table[byte as usize]);
        let size = i - start + 1;
        if (size >= min_size && (h & mask) == 0) || size >= max_size {
            boundaries.push(i + 1);
            start = i + 1;
            h = 0;
        }
    }
    if start < data.len() {
        boundaries.push(data.len());
    }
    boundaries
}

/// Split `data` into content-defined chunks.
#[must_use]
pub fn chunk(data: &[u8], min_size: usize, avg_size: usize, max_size: usize) -> Vec<&[u8]> {
    let boundaries = find_boundaries(data, min_size, avg_size, max_size);
    let mut chunks = Vec::with_capacity(boundaries.len());
    let mut start = 0;
    for b in boundaries {
        chunks.push(&data[start..b]);
        start = b;
    }
    chunks
}

// ── content-addressed chunk store ───────────────────────────────────────────────────────────────

/// A content-addressed, deduplicated chunk store — `sangdb::Store` (a `hashtrinity::Table`) keyed
/// by each chunk's hex BLAKE3 digest.
///
/// `Clone` (like [`Lorelake`]'s own derive below) is what makes the wire layer's
/// pointer-swap-as-transaction reads possible (`bedrock::sangdb::Versioned`): a reader pins a
/// private snapshot by cloning the whole store once, cheaply relative to re-scanning it under a
/// lock for the duration of a request — content-addressing means every clone still shares no
/// mutable state with the original, so a concurrent writer can never observe or corrupt a
/// snapshot a reader is holding.
#[derive(Clone)]
pub struct ChunkStore {
    /// Chunks whose BYTES are resident — freshly committed, or pulled from a peer.
    pub(crate) chunks: Store<String, Vec<u8>>,
    /// Chunks known to exist on disk, by the directory backing them. Holds no bytes, so a lake of
    /// any size opens at a cost proportional to its chunk COUNT, not its size.
    pub(crate) backed: Store<String, std::path::PathBuf>,
}

impl Default for ChunkStore {
    fn default() -> Self {
        ChunkStore { chunks: Store::new(), backed: Store::new() }
    }
}

impl ChunkStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Store a chunk, deduped by content hash — putting bytes already present is a no-op, since
    /// the key already holds them (the `set` merge's own fixed point).
    pub fn put_chunk(&mut self, data: &[u8]) -> String {
        let hash = to_hex(&blake3(data));
        if self.chunks.get(&hash).is_none() {
            self.chunks.put(hash.clone(), data.to_vec());
        }
        hash
    }

    #[must_use]
    pub fn get_chunk(&self, hash: &str) -> Option<&Vec<u8>> {
        self.chunks.get(&hash.to_string())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    // ── the resident/backed split ────────────────────────────────────────────────────────────
    //
    // WHY. `chunks` holds every chunk's BYTES, and [`load_from_dir`] used to `fs::read` all of
    // them at startup, so opening a lake cost RAM proportional to the corpus. That is fine at
    // 9.3 GB and impossible at 836 GB — the RSNA corpus is 819,759 objects, and no amount of
    // machine makes "load it all first" correct (`Substrate/Collapse.streaming_law`: certify the
    // seed once, then read each contact AT ITS COORDINATE — never re-scan, never materialise).
    //
    // The fix is a second, byte-free face: `backed` records that a hash IS present on disk
    // without holding its bytes. Reads resolve in the order the data actually lives —
    //
    //   resident (RAM, just committed) → backed (this disk) → peer/external ([`Lorelake::peer_fetch`])
    //
    // — and only the first leg costs memory. `pread` at an offset, not `mmap`: a mapping per
    // chunk would burn one VMA each (428k of them at a 2 MiB average chunk) to buy nothing, since
    // a chunk is read once and streamed onward.

    /// Register a chunk as present on disk under `dir` without reading its bytes.
    ///
    /// The membership face (`NB`, `Table::mark`): the answer to "do I have chunk X" is a local
    /// O(1) probe, exactly as content-addressing promises, and it costs a hash key rather than a
    /// chunk of bytes.
    pub fn mark_backed(&mut self, hash: &str, dir: &Path) {
        self.backed.put(hash.to_string(), dir.to_path_buf());
    }

    /// Whether `hash` is resident in RAM or backed by a file this store knows about.
    #[must_use]
    pub fn has_chunk(&self, hash: &str) -> bool {
        self.chunks.get(&hash.to_string()).is_some()
            || self.backed.get(&hash.to_string()).is_some()
    }

    /// Number of chunks known but not resident — the ones that cost an index entry, not bytes.
    #[must_use]
    pub fn backed_len(&self) -> usize {
        self.backed.len()
    }

    /// All known chunk hashes (resident + backed, deduped). The index endpoint uses this.
    pub fn iter_hashes(&self) -> impl Iterator<Item = &String> {
        self.chunks.keys().chain(self.backed.keys())
    }

    /// Read one chunk into `buf`, from RAM if resident and otherwise from its backing file.
    ///
    /// `buf` is cleared and refilled, so a caller streaming a whole artifact reuses ONE buffer and
    /// peak RSS is the largest single chunk rather than the corpus. Returns `false` when the chunk
    /// is neither resident nor backed — the caller's cue to go to a peer.
    ///
    /// The bytes are re-hashed on the disk path for the same reason [`load_from_dir`] does it: a
    /// filename is a claim, and content addressing is only worth anything if it is checked.
    #[must_use]
    pub fn read_chunk_into(&self, hash: &str, buf: &mut Vec<u8>) -> bool {
        buf.clear();
        if let Some(bytes) = self.chunks.get(&hash.to_string()) {
            buf.extend_from_slice(bytes);
            return true;
        }
        let Some(dir) = self.backed.get(&hash.to_string()) else {
            return false;
        };
        let Ok(bytes) = std::fs::read(chunk_path(dir, hash)) else {
            return false;
        };
        if to_hex(&blake3(&bytes)) != hash {
            return false; // corrupt or tampered on disk — refuse rather than serve it
        }
        *buf = bytes;
        true
    }
}

// ── the table of contents: co-located index segments ─────────────────────────────────────────────
//
// memvid (github.com/memvid/memvid) keeps a whole corpus in ONE `.mv2` file — header, compressed   CITATION-EXEMPT: memvid, a tree outside `fold`
// append-only data segments, then a lexical + a vector + a *time* index, then a TOC/footer of
// segment offsets — under the rule "no `.wal`, `.lock`, `.shm`, or sidecar files. Ever." lorelake
// already had the data half of that shape (content-defined chunks, content-addressed, deduped);
// what it did not have was the TOC, so a room's lexical/vector/time indexes lived *beside* the
// commit as sidecars. `proof/Runtime/SangDb.lean` §2 names the same gap on its own side ("Small     CITATION-EXEMPT: sanguine's unmerged branch `origin/sang-data`
// catalog metadata (`schema.tsv`, a `<col>.dict` per text column) still lives as plain side
// files"). With a TOC, a room/table ships as one addressed blob and `Version` is its footer.
//
// **What is deliberately NOT copied: memvid's embedded 1–64 MB WAL.** A lorelake commit is already
// atomic by content-addressing — every data chunk, every index segment and the manifest are
// immutable objects named by their own hash, so a crash mid-commit leaves unreferenced objects,
// never a torn one, and the single mutable step is the ref pointer swap (`refs.put`), which
// `crate::Versioned<Lorelake>` already makes a publish-a-new-snapshot operation. A WAL
// exists to protect an in-place mutation; there is no in-place mutation here to protect. Adding
// one would be the second mechanism for a property the first already has.
//
// **The one discipline (do not invent storage).** An index segment is NOT a new store: it is bytes
// put through the SAME [`ChunkStore::put_chunk`] the data chunks go through, referenced from the
// manifest by content hash. So dedup, [`Lorelake::absorb`], [`Lorelake::fork_ref`], `seal_to_dir`
// and the peer-sync primitives all keep working unchanged, and two commits sharing an index segment
// share the *object* — zero new bytes, exactly as two commits sharing a data chunk do.

/// Which face a co-located index segment serves — this module's three faces (B=STORE, NB=SELECT,
/// B/U=FOLD over time) made addressable instead of implied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexKind {
    /// posting/membership — [`PostingIndex`]'s serialized form (`WHERE`/`LIKE`/BM25).
    Lex,
    /// resonance/ANN — [`lsh::LshIndex`]'s serialized form.
    Vec,
    /// Chronological, and **first-class**: journal order alone only tells you where an item sits,
    /// never that a whole span can be skipped. A `Time` segment carries a zone map, so a period
    /// query prunes before a byte is read ([`Lorelake::time_segments`]).
    Time,
}

impl IndexKind {
    /// One-char tag — used both in the version's hash preimage and in `seal_to_dir`'s TSV line, so
    /// there is one spelling of a kind on disk and in the hash, never two.
    #[must_use]
    pub fn tag(self) -> char {
        match self {
            IndexKind::Lex => 'l',
            IndexKind::Vec => 'v',
            IndexKind::Time => 't',
        }
    }

    #[must_use]
    pub fn from_tag(c: char) -> Option<Self> {
        match c {
            'l' => Some(IndexKind::Lex),
            'v' => Some(IndexKind::Vec),
            't' => Some(IndexKind::Time),
            _ => None,
        }
    }
}

/// One co-located index segment: which object holds its bytes (`hash`, in the *same* [`ChunkStore`]
/// the data chunks live in), where it sits in the assembled artifact (`offset`/`len`), and the zone
/// map that lets a query rule it out before reading it.
///
/// `zone` is [`partition::PartitionStats`] verbatim — the Snowflake-style min/max this crate already
/// prunes columns with ([`partition::PartitionStats::can_match`], `proof/Runtime/SangDb.lean`'s      CITATION-EXEMPT: sanguine's unmerged branch `origin/sang-data`
/// `canPrunePartition`) — **not** a second pruning mechanism. For a [`IndexKind::Time`] segment
/// `min`/`max` are the oldest/newest timestamp the segment covers and `rows` its item count; for
/// `Lex`/`Vec` they are the segment's own document-id range, which is what makes a segment list
/// mergeable in any order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSegment {
    pub kind: IndexKind,
    pub hash: String,
    pub offset: usize,
    pub len: usize,
    pub zone: PartitionStats,
}

/// An index segment on its way in — the bytes plus their zone map, before the segment has an
/// address or an offset (both of which the commit assigns).
pub struct IndexInput<'a> {
    pub kind: IndexKind,
    pub bytes: &'a [u8],
    pub zone: PartitionStats,
}

impl<'a> IndexInput<'a> {
    #[must_use]
    pub fn new(kind: IndexKind, bytes: &'a [u8], min: u64, max: u64, rows: usize) -> Self {
        IndexInput { kind, bytes, zone: PartitionStats { min, max, rows } }
    }

    /// A [`IndexKind::Time`] segment over `timestamps` — the zone map is the period the segment
    /// covers, computed once at write time exactly as `partition::PartitionedColumn::build`
    /// computes a column partition's min/max.
    ///
    /// `u64` epoch seconds, not [`Note`]'s `i64`: the zone map IS `PartitionStats`, whose min/max
    /// are `u64`, and reusing it verbatim is the whole point. Pre-1970 timestamps are therefore out
    /// of range — named here rather than silently wrapped. An empty `timestamps` yields an empty
    /// zone (`min > max`), which [`PartitionStats::can_match`] rules out for every window, so an
    /// empty segment is pruned by the ordinary path rather than by a special case.
    #[must_use]
    pub fn time(bytes: &'a [u8], timestamps: &[u64]) -> Self {
        let min = timestamps.iter().copied().min().unwrap_or(u64::MAX);
        let max = timestamps.iter().copied().max().unwrap_or(0);
        IndexInput { kind: IndexKind::Time, bytes, zone: PartitionStats { min, max, rows: timestamps.len() } }
    }
}

// ── versions ─────────────────────────────────────────────────────────────────────────────────────

/// A dataset/model version: the ordered chunk hashes that reconstitute it, plus a parent link
/// forming a version chain — mirroring Lore's `MutableStore` (a ref points through to immutable
/// content) and `lore-revision`'s commit-with-parent model.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub chunk_hashes: Vec<String>,
    /// The versions this one descends from, oldest-lineage first.
    ///
    /// A `Vec` and not an `Option` because **merge has to be representable**. Federation makes
    /// the chunk and manifest layers safe for free — both are content-addressed, so concurrent
    /// writers converge on identical objects. The ref does not: two peers that both commit onto
    /// `A` produce `B1` and `B2`, and with one parent each there is no version that descends
    /// from both, so the divergence can only be resolved by discarding someone's work. Git has
    /// N parents for exactly this reason.
    ///
    /// Hash-compatible with the single-parent form it replaces: [`content_hash`](Self::content_hash)
    /// feeds parents in order, so a one-element list produces byte-identical input to the old
    /// `Some(p)` and therefore the same hash. Stored histories keep resolving.
    pub parents: Vec<String>,
    pub total_bytes: usize,
    /// The table of contents — the co-located lexical/vector/time index segments this version
    /// ships WITH its data, so a room/table is one addressed blob instead of a commit plus three
    /// sidecar indexes. Empty is the ordinary case for a plain byte commit and costs nothing:
    /// [`content_hash`](Self::content_hash) feeds an empty TOC zero bytes, so a pre-TOC version
    /// still hashes exactly as it did and every stored history keeps resolving — the same
    /// compatibility rule `parents` follows above.
    pub toc: Vec<IndexSegment>,
}

impl Version {
    /// The single parent, for the linear case — `None` at a root, and the first parent of a
    /// merge (git's `HEAD^1`), which is what a linear log walk should follow.
    #[must_use]
    pub fn parent(&self) -> Option<&String> {
        self.parents.first()
    }

    /// More than one parent: this version reconciled a divergence.
    #[must_use]
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }

    /// The version's own content hash: identical chunk sequence + identical parent always hashes
    /// to the SAME version, never a fresh one — content-addressing applied one level up. Public
    /// so a peer-sync caller ([`Lorelake::register_version`]) can verify a RECEIVED manifest's
    /// claimed hash actually matches its content before trusting it.
    #[must_use]
    pub fn content_hash(&self) -> String {
        let mut buf = Vec::new();
        for h in &self.chunk_hashes {
            buf.extend_from_slice(h.as_bytes());
            buf.push(b'\n');
        }
        // No separator between parents: a one-element list must hash exactly as the old
        // single-`Option` form did, or every stored version's hash changes.
        for p in &self.parents {
            buf.extend_from_slice(p.as_bytes());
        }
        // The TOC folds in AFTER the parents, and an EMPTY toc contributes nothing at all — so a
        // version with no co-located indexes hashes byte-identically to the pre-TOC form. Same
        // compatibility rule the `parents` migration above followed. With a TOC present the
        // indexes are part of the artifact's identity, which is the point: the same rows indexed
        // two different ways are two different artifacts, and re-committing the SAME rows with the
        // SAME indexes resolves to the SAME version and stores nothing new.
        for seg in &self.toc {
            buf.push(b'\n');
            buf.push(seg.kind.tag() as u8);
            buf.extend_from_slice(seg.hash.as_bytes());
            buf.extend_from_slice(
                format!(":{}:{}:{}:{}:{}", seg.offset, seg.len, seg.zone.min, seg.zone.max, seg.zone.rows).as_bytes(),
            );
        }
        to_hex(&blake3(&buf))
    }

    /// The TOC entries of one face, with their positions — what a lexical/vector/time query reads
    /// to decide which segments to touch.
    #[must_use]
    pub fn segments(&self, kind: IndexKind) -> Vec<(usize, &IndexSegment)> {
        self.toc.iter().enumerate().filter(|(_, s)| s.kind == kind).collect()
    }

    /// The size of the ONE artifact this version names: its data bytes followed by every
    /// co-located index segment. `total_bytes` stays the DATA length (every existing caller,
    /// `PeerInventory` and the persisted manifest included, means that by it); the artifact length
    /// is the derived number, never a second stored field that could disagree.
    #[must_use]
    pub fn artifact_len(&self) -> usize {
        self.total_bytes + self.toc.iter().map(|s| s.len).sum::<usize>()
    }
}

/// The exact delta between two versions (`WebTrainer.lean`'s `webtrainer_delta_free`, specialized   CITATION-EXEMPT: `Song/WebTrainer` is on no `song` branch — claim unverified
/// to a chunk-hash set difference) — never a heuristic diff.
#[derive(Debug, Clone, PartialEq)]
pub struct Diff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub shared: usize,
}

/// Chunk hashes still missing after a manifest arrives — the caller's shopping list for
/// [`Lorelake::peer_fetch`] or an external fallback.
#[derive(Debug, Clone)]
pub struct MissingChunks {
    pub needed: Vec<String>,
    pub already_have: usize,
}

/// The chunk-hash → raw-bytes map backing lorelake — a `hashtrinity::Table` keyed
/// by hex BLAKE3 strings, so transport-layer code uses the same `to_hex(blake3(data))` naming
/// without going through version/reference machinery.

/// Which chunks a peer claims to have for a given version — the compact response a `peer_fetch`
/// handshake returns so the caller knows what to ask for next.
#[derive(Debug, Clone)]
pub struct PeerInventory {
    pub version_hash: String,
    pub chunk_hashes: Vec<String>,
    pub total_bytes: usize,
}

/// Who committed a version, when, and why.
///
/// Deliberately *beside* [`Version`] rather than inside it. `Version::content_hash` is pure
/// content plus parent, which is what makes an unchanged re-commit resolve to the same hash and
/// store nothing new — folding a timestamp in would break that and turn every idempotent save
/// into a new object. Git accepts that cost; here dedup is the point, so the metadata is an
/// annotation keyed by version hash instead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// Seconds since the Unix epoch. An `i64` and not a `SystemTime` for the same reason
    /// `work.rs` uses day numbers: this crate compiles to wasm, where clocks are the host's job.
    pub timestamp: i64,
    pub author: String,
    pub message: String,
}

impl Note {
    pub fn new(message: impl Into<String>) -> Self {
        Note { timestamp: 0, author: String::new(), message: message.into() }
    }

    pub fn by(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    pub fn at(mut self, timestamp: i64) -> Self {
        self.timestamp = timestamp;
        self
    }
}

/// What happened to a ref when a peer's version arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Received {
    /// The ref moved forward to the received version.
    FastForwarded,
    /// The received version is already in our history — nothing to do.
    AlreadyHave,
    /// Both sides have commits the other lacks. The manifest is stored either way; resolving
    /// this needs content the caller has to produce, then [`Lorelake::merge`].
    Diverged { ours: String, theirs: String },
    /// The claimed hash did not match the content, or a referenced chunk has not arrived.
    Rejected,
}

/// One entry of a history walk — a version, its annotation if it has one, and its size.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub version: String,
    pub parent: Option<String>,
    pub total_bytes: usize,
    pub note: Option<Note>,
}

/// The versioned store: chunks + manifests (version -> chunk list) + refs (name -> current
/// version), the three layers DVC/Oxen/git all split the same way.
///
/// `Clone` is deliberate and load-bearing, not incidental: it is what lets
/// `bedrock::sangdb::Versioned<Lorelake>` implement the pointer-swap-as-transaction read pattern
/// entirely in terms of this struct's own existing methods — a writer clones the current
/// snapshot, mutates the clone via `commit`/`commit_onto`/`delete_ref` exactly as before, then
/// publishes it; a reader pins an `Arc` of a snapshot and reads through `resolve_ref`/`checkout`/
/// `log` with no lock held at all. No new versioning concept, just this struct made shareable
/// across concurrent readers without a `Mutex` serializing them against every writer.
#[derive(Clone)]
pub struct Lorelake {
    pub(crate) chunk_size: (usize, usize, usize),
    pub(crate) chunks: ChunkStore,
    pub(crate) manifests: Store<String, Version>,
    pub(crate) refs: Store<String, String>,
    /// version hash → who/when/why. Sparse: an unannotated version is normal, not an error.
    pub(crate) notes: Store<String, Note>,
    /// Ontology row face: `(kind, id)` → chunk hash. **Entities are chunks** — the SyntaxTerm
    /// value lives in `chunks` keyed by BLAKE3 hash of its JSON serialization. The row table
    /// is a name → hash index, no payload duplication. One chunk face, one row face, one
    /// storage layer. Identical entities dedupe for free (the chunk store's `set`-merge).
    pub rows: Table<crate::ontology_types::RowKey, String>,
    /// Ontology edge face: `(from, to)` → `Relationship`. The 5th of sangdb's five faces.
    pub edges: Table<(String, String), crate::ontology_types::Relationship>,
    /// Ontology posting face: token → record id.
    pub posting: Table<String, String>,
    /// Ontology count face: `(dim, key)` → `CountStat`. The B/U accumulator.
    pub counts: Table<crate::ontology_types::RowKey, crate::ontology_types::CountStat>,
    /// Ontology stream face: append-only `OntologyEvent` log.
    pub log: crate::Log<crate::ontology_types::OntologyEvent>,
}

impl Lorelake {
    /// **SANDBOX / FORK: clone the entire store, mutate the clone freely, merge or discard.**
    ///
    /// `Lorelake: Clone` is implemented field-wise: every `Table`, the `ChunkStore`, the `Log`,
    /// all derive `Clone`. So `store.clone()` is the FORK — a deep snapshot of every face
    /// (chunks, rows, edges, posting, counts, log, manifests, refs, notes) that the caller can
    /// mutate in isolation. The two are content-addressed: a chunk on the parent and a chunk
    /// on the fork with the same hash are byte-identical, so dedup is preserved across the
    /// fork.
    ///
    /// **To commit a fork back to the parent:** `store.merge_from(fork)` — folds the fork's
    /// tables into the parent. Last-write-wins on key collision (a fork that re-PUT'd a row
    /// overwrites the parent's version). The fork's event log is appended to the parent's.
    ///
    /// **To discard:** just drop the fork. No side-effects on the parent.
    ///
    /// **Sandbox pattern:**
    /// ```ignore
    /// let base = state.lake.pin().await;          // snapshot read
    /// drop(base);
    /// let mut sandbox = state.lake.write(|l| l.clone()).await;  // fork
    /// sandbox.put_row("user", "alice", &profile); // mutate freely
    /// if validate(&sandbox).await {
    ///     state.lake.write(|l| l.merge_from(sandbox)).await;  // commit
    /// }
    /// // else drop(sandbox) — discarded, parent unchanged
    /// ```
    pub fn merge_from(&mut self, fork: Lorelake) {
        // Chunks: content-addressed, so the merge is monotonic — every chunk on the fork is
        // already deduped by hash. We re-PUT each to ensure the parent sees the fork's additions
        // (cheap when the hash already exists in the parent's chunk store — `set`-merge is a
        // no-op). We walk the fork's `chunks` by hash and `get` each one, then `put_chunk` to
        // the parent. Same dedup; no data lost.
        for (hash, _) in fork.chunks.chunks.iter() {
            let hash = hash.to_string();
            let mut buf = Vec::new();
            if fork.chunks.read_chunk_into(&hash, &mut buf) {
                self.chunks.put_chunk(&buf);
            }
        }
        // Manifests, refs, notes — last-write-wins on key. Content-addressed manifests
        // are dedup-safe (same hash = same bytes); the versioned refs/nots are just
        // `(name, hash)` / `(hash, note)` pairs.
        for (k, v) in fork.manifests.iter() {
            self.manifests.put(k.clone(), v.clone());
        }
        for (k, v) in fork.refs.iter() {
            self.refs.put(k.clone(), v.clone());
        }
        for (k, v) in fork.notes.iter() {
            self.notes.put(k.clone(), v.clone());
        }
        // Ontology row/edge/posting/counts faces — the bulk of the mutation. Last-write-wins
        // on the row key (matches the per-row `put_row` semantics; the parent is unchanged
        // for rows the fork didn't touch, since `put` on an absent key is a no-op-elsewhere).
        for (k, v) in fork.rows.iter() {
            self.rows.put(k.clone(), v.clone());
        }
        for (k, v) in fork.edges.iter() {
            self.edges.put(k.clone(), v.clone());
        }
        for (k, v) in fork.posting.iter() {
            self.posting.put(k.clone(), v.clone());
        }
        for (k, v) in fork.counts.iter() {
            self.counts.put(k.clone(), v.clone());
        }
        // Event log — append the fork's events. The parent's log is unchanged for events the
        // fork didn't emit; replaying the merged log gives a faithful history.
        for event in fork.log.as_slice() {
            self.log.push(event.clone());
        }
    }

    #[must_use]
    pub fn new(min_size: usize, avg_size: usize, max_size: usize) -> Self {
        Lorelake {
            chunk_size: (min_size, avg_size, max_size),
            chunks: ChunkStore::new(),
            manifests: Store::new(),
            refs: Store::new(),
            notes: Store::new(),
            rows: Table::new(),
            edges: Table::new(),
            posting: Table::new(),
            counts: Table::new(),
            log: crate::Log::new(),
        }
    }

    /// Commit `data` under `ref_name`: chunk it, dedup each chunk, chain a new [`Version`] to
    /// whatever `ref_name` currently points at, advance the ref, return the new version's hash.
    pub fn commit(&mut self, ref_name: &str, data: &[u8]) -> String {
        let parents = self.refs.get(&ref_name.to_string()).cloned().into_iter().collect();
        self.commit_onto(ref_name, data, parents)
    }

    /// Commit with explicit parents — the primitive [`commit`](Self::commit) and
    /// [`merge`](Self::merge) are both written in terms of.
    pub fn commit_onto(&mut self, ref_name: &str, data: &[u8], parents: Vec<String>) -> String {
        self.commit_indexed_onto(ref_name, data, &[], parents)
    }

    // ── one artifact: data + co-located indexes ──────────────────────────────────────────────
    //
    // The four methods below are the whole TOC surface. They add no storage: every index segment
    // goes through `ChunkStore::put_chunk`, the same call `commit`'s own data chunks make, so
    // dedup/`absorb`/`fork_ref`/`seal_to_dir`/peer-sync need no change to keep working.

    /// Commit `data` together with its lexical/vector/time indexes — the whole room as ONE
    /// addressed blob, `Version` its footer.
    pub fn commit_indexed(&mut self, ref_name: &str, data: &[u8], indexes: &[IndexInput<'_>]) -> String {
        let parents = self.refs.get(&ref_name.to_string()).cloned().into_iter().collect();
        self.commit_indexed_onto(ref_name, data, indexes, parents)
    }

    /// The one primitive [`commit`](Self::commit), [`commit_onto`](Self::commit_onto) and
    /// [`commit_indexed`](Self::commit_indexed) are all written in terms of — an empty `indexes`
    /// is exactly the pre-TOC behaviour, byte-identical hash included.
    pub fn commit_indexed_onto(
        &mut self,
        ref_name: &str,
        data: &[u8],
        indexes: &[IndexInput<'_>],
        parents: Vec<String>,
    ) -> String {
        let (min, avg, max) = self.chunk_size;
        let chunk_hashes: Vec<String> = chunk(data, min, avg, max).into_iter().map(|c| self.chunks.put_chunk(c)).collect();
        let toc = self.file_segments(data.len(), indexes);
        let version = Version { chunk_hashes, parents, total_bytes: data.len(), toc };
        let hash = version.content_hash();
        self.manifests.put(hash.clone(), version);
        self.refs.put(ref_name.to_string(), hash.clone());
        hash
    }

    /// Address each index segment and lay it out after the data region. `put_chunk`'s fixed point
    /// is what makes an unchanged segment free: identical bytes hash to the identical key, the
    /// store already holds them, nothing is written.
    fn file_segments(&mut self, start: usize, indexes: &[IndexInput<'_>]) -> Vec<IndexSegment> {
        let mut offset = start;
        let mut toc = Vec::with_capacity(indexes.len());
        for input in indexes {
            let hash = self.chunks.put_chunk(input.bytes);
            toc.push(IndexSegment { kind: input.kind, hash, offset, len: input.bytes.len(), zone: input.zone });
            offset += input.bytes.len();
        }
        toc
    }

    /// THE STREAMING LAW applied to the indexes: append `new_data` and file ONE new segment per
    /// face covering only that delta. Every earlier data chunk AND every earlier index segment is
    /// carried forward BY HASH — nothing is re-chunked, nothing is re-indexed — so the work is
    /// O(|Δ|) in the new item, never O(|artifact|). This is what makes "add an item" cheap: the
    /// alternative (rebuild the lexical/vector/time index over the whole corpus) is precisely the
    /// cold full re-scan the streaming law forbids as an operating mode.
    ///
    /// Query-side, a face is then the order-free merge over its segments (`§3`): union for `Lex`,
    /// candidate-union-then-rerank for `Vec`, and for `Time` a zone-map prune first. The earlier
    /// segments' *offsets* move as the data region grows; their *objects* do not, so the
    /// re-layout costs a new manifest (tens of bytes) and zero new chunk bytes.
    ///
    /// `None` when `ref_name` has no version yet — the first commit is
    /// [`commit_indexed`](Self::commit_indexed).
    pub fn append_indexed(&mut self, ref_name: &str, new_data: &[u8], indexes: &[IndexInput<'_>]) -> Option<String> {
        let head = self.resolve_ref(ref_name)?;
        let prev = self.manifests.get(&head)?.clone();
        let (min, avg, max) = self.chunk_size;

        let mut chunk_hashes = prev.chunk_hashes;
        chunk_hashes.extend(chunk(new_data, min, avg, max).into_iter().map(|c| self.chunks.put_chunk(c)));
        let total_bytes = prev.total_bytes + new_data.len();

        let mut toc = Vec::with_capacity(prev.toc.len() + indexes.len());
        let mut offset = total_bytes;
        for seg in prev.toc {
            let len = seg.len;
            toc.push(IndexSegment { offset, ..seg });
            offset += len;
        }
        toc.extend(self.file_segments(offset, indexes));

        let version = Version { chunk_hashes, parents: vec![head], total_bytes, toc };
        let hash = version.content_hash();
        self.manifests.put(hash.clone(), version);
        self.refs.put(ref_name.to_string(), hash.clone());
        Some(hash)
    }

    /// The ONE artifact, assembled: the version's data bytes followed by every co-located index
    /// segment in TOC order. The single-file blob memvid's `.mv2` is — reconstituted from
    /// content-addressed objects rather than stored as a file, so it never stops deduplicating.
    /// `None` if any referenced object is absent (the same all-or-nothing rule
    /// [`checkout`](Self::checkout) applies to data chunks).
    #[must_use]
    pub fn artifact(&self, version_hash: &str) -> Option<Vec<u8>> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut out = Vec::with_capacity(version.artifact_len());
        // ONE buffer, reused across every chunk: peak transient RSS is the largest single chunk,
        // not the artifact (which `out` already holds once, by contract).
        let mut buf = Vec::new();
        for h in &version.chunk_hashes {
            if !self.chunks.read_chunk_into(h, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        for seg in &version.toc {
            if !self.chunks.read_chunk_into(&seg.hash, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        Some(out)
    }

    /// One index segment's bytes, by TOC position — the read a query performs AFTER pruning has
    /// decided the segment is worth touching.
    #[must_use]
    pub fn read_segment(&self, version_hash: &str, at: usize) -> Option<&Vec<u8>> {
        let seg = self.manifests.get(&version_hash.to_string())?.toc.get(at)?;
        self.chunks.get_chunk(&seg.hash)
    }

    /// Which [`IndexKind::Time`] segments of `version_hash` could hold an item in `[from, to]` —
    /// decided from the TOC's zone maps ALONE, before a single index byte is read or even looked
    /// up.
    ///
    /// This is `proof/Runtime/SangDb.lean`'s `canPrunePartition` applied to a time RANGE instead     CITATION-EXEMPT: sanguine's unmerged branch `origin/sang-data`
    /// of a single value, and it is the SAME predicate, not a second one:
    /// [`partition::PartitionStats::can_match`] called twice. `Ge from` refutes "every item in
    /// this segment is older than the window"; `Le to` refutes "every item is newer". A segment
    /// failing either is provably empty for the window and is skipped entirely — which is why the
    /// prune still holds when its bytes are not present at all.
    #[must_use]
    pub fn time_segments(&self, version_hash: &str, from: u64, to: u64) -> Vec<usize> {
        let Some(version) = self.manifests.get(&version_hash.to_string()) else {
            return Vec::new();
        };
        version
            .segments(IndexKind::Time)
            .into_iter()
            .filter(|(_, s)| s.zone.can_match(Op::Ge, from) && s.zone.can_match(Op::Le, to))
            .map(|(i, _)| i)
            .collect()
    }

    /// The pruned time-range read: consult the zone maps, then read ONLY what pruning could not
    /// rule out. A pruned segment is never passed to [`read_segment`](Self::read_segment) at all —
    /// the same prune-then-scan shape `partition::PartitionedColumn::scan_where` uses for a column.
    #[must_use]
    pub fn read_time_range(&self, version_hash: &str, from: u64, to: u64) -> Vec<&Vec<u8>> {
        self.time_segments(version_hash, from, to)
            .into_iter()
            .filter_map(|at| self.read_segment(version_hash, at))
            .collect()
    }

    /// Is `ancestor` reachable from `descendant` by walking parents?
    ///
    /// The fast-forward test. Follows *every* parent, not just the first, so a merge's second
    /// lineage counts as ancestry — otherwise re-receiving a branch you already merged would
    /// look like divergence forever. Delegates to the one shared walk
    /// ([`is_ancestor_in`]); this method's own copy of the BFS was the second.
    #[must_use]
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        let parents_of = |h: &str| self.manifests.get(&h.to_string()).map(|v| v.parents.clone());
        is_ancestor_in(parents_of, ancestor, descendant)
    }

    /// Fold another lake into this one — the union of two members' stores.
    ///
    /// This is `Federation.lean`'s `federation_reconstructed` made operational: a federation's
    /// content is exactly the union of its members', and content-addressing is what makes that
    /// union safe to take blindly. Chunks and manifests are immutable and keyed by their own
    /// hash, so absorbing cannot invalidate anything already held; only the *ref* layer is
    /// mutable, and it gets the same fast-forward rule [`receive`](Self::receive) applies.
    ///
    /// Nothing of ours is lost: a ref only this lake knows about survives, and a ref where we
    /// are ahead is left where it is. Returns what happened per contended ref, so a caller can
    /// tell "picked up their work" from "we have diverged and something must merge".
    pub fn absorb(&mut self, other: &Lorelake) -> Vec<(String, Received)> {
        for (hash, bytes) in other.chunks.chunks.iter() {
            if !self.chunks.has_chunk(hash) {
                self.chunks.put_chunk(bytes);
            }
        }
        // ── and the chunks `other` holds only as a BACKING ────────────────────────────────────
        //
        // A lake from [`load_from_dir`] holds ZERO resident bytes by design — it registers hashes
        // and reads each chunk at its coordinate when asked (`ChunkStore::read_chunk_into`). The
        // loop above sees an empty map on such a peer, so absorbing from a shared directory used to
        // carry the manifests and the refs and NOT the content: `resolve_ref` fast-forwarded and
        // the following `checkout` returned `None`. The bytes are materialized here rather than the
        // backing being copied, because `self` must still serve the version after `other` and its
        // directory are gone — a borrowed path is not a chunk.
        let mut buf = Vec::new();
        for (hash, _) in other.chunks.backed.iter() {
            let hash = hash.to_string();
            if !self.chunks.has_chunk(&hash) && other.chunks.read_chunk_into(&hash, &mut buf) {
                self.chunks.put_chunk(&buf);
            }
        }
        for (hash, version) in other.manifests.iter() {
            if self.manifests.get(&hash.to_string()).is_none() {
                self.manifests.put(hash.to_string(), version.clone());
            }
        }
        for (hash, note) in other.notes.iter() {
            if self.notes.get(&hash.to_string()).is_none() {
                self.notes.put(hash.to_string(), note.clone());
            }
        }

        let mut outcomes = Vec::new();
        let incoming: Vec<(String, String)> = other
            .refs
            .iter()
            .map(|(n, h)| (n.to_string(), h.clone()))
            .collect();
        for (name, theirs) in incoming {
            let outcome = match self.resolve_ref(&name) {
                None => {
                    self.refs.put(name.clone(), theirs);
                    Received::FastForwarded
                }
                Some(ours) if ours == theirs => Received::AlreadyHave,
                Some(ours) if self.is_ancestor(&theirs, &ours) => Received::AlreadyHave,
                Some(ours) if self.is_ancestor(&ours, &theirs) => {
                    self.refs.put(name.clone(), theirs);
                    Received::FastForwarded
                }
                Some(ours) => Received::Diverged { ours, theirs },
            };
            outcomes.push((name, outcome));
        }
        outcomes
    }

    /// Point a ref at an existing version — `git branch <name> <commit>`.
    ///
    /// Without this a second writer has no way to *start* from a shared point: it can restore the
    /// content of a version, but its own ref stays unset, so its first commit is parentless and
    /// [`merge_base`](Self::merge_base) finds nothing in common. The parent link is what makes two
    /// writers a divergence rather than two unrelated histories.
    ///
    /// `false` when the version is unknown, so a typo cannot leave a ref pointing at nothing.
    pub fn fork_ref(&mut self, new_ref: &str, from_version: &str) -> bool {
        if self.manifests.get(&from_version.to_string()).is_none() {
            return false;
        }
        self.refs.put(new_ref.to_string(), from_version.to_string());
        true
    }

    /// The most recent common ancestor of two versions — the base a three-way merge needs.
    ///
    /// Without it a merge cannot tell an *addition* from a *deletion*: "present on one side only"
    /// means "they added it" if it is absent from the base and "we deleted it" if it is present,
    /// and those want opposite outcomes.
    ///
    /// Breadth-first from `a`, so the first ancestor of `b` that it reaches is the nearest one.
    /// `None` when the two have no shared history at all, which is a valid state — two lakes that
    /// were never related — and the caller then merges against an empty base.
    #[must_use]
    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        let mut b_ancestors: Store<String, bool> = Store::new();
        let mut stack = vec![b.to_string()];
        while let Some(hash) = stack.pop() {
            if b_ancestors.has(&hash) {
                continue;
            }
            b_ancestors.mark(hash.clone());
            if let Some(version) = self.manifests.get(&hash) {
                stack.extend(version.parents.iter().cloned());
            }
        }

        let mut seen: Store<String, bool> = Store::new();
        let mut queue = std::collections::VecDeque::from(vec![a.to_string()]);
        while let Some(hash) = queue.pop_front() {
            if seen.has(&hash) {
                continue;
            }
            seen.mark(hash.clone());
            if b_ancestors.has(&hash) {
                return Some(hash);
            }
            if let Some(version) = self.manifests.get(&hash) {
                queue.extend(version.parents.iter().cloned());
            }
        }
        None
    }

    /// Reconcile two versions into one that descends from both.
    ///
    /// This is the operation federation needs and content-addressing cannot supply on its own.
    /// Chunks and manifests converge for free — identical content is literally the same object —
    /// but a ref is a mutable pointer, and two peers who both commit onto `A` produce `B1` and
    /// `B2` with no version below both. Without a merge the only resolutions are "pick one and
    /// discard the other's work" or "diverge permanently".
    ///
    /// `data` is the reconciled content, which the *caller* computes: lorelake stores versions,
    /// it does not know what merging two documents means. For TechDocs that is a workspace-level
    /// union; for a model checkpoint it is something else entirely.
    ///
    /// Fast-forwards instead of merging when one side is already an ancestor of the other —
    /// recording a merge there would add a version that changes nothing.
    pub fn merge(
        &mut self,
        ref_name: &str,
        ours: &str,
        theirs: &str,
        data: &[u8],
        note: Note,
    ) -> String {
        if self.is_ancestor(theirs, ours) {
            // Already have their work.
            self.refs.put(ref_name.to_string(), ours.to_string());
            return ours.to_string();
        }
        if self.is_ancestor(ours, theirs) {
            // Pure fast-forward: their history contains ours.
            self.refs.put(ref_name.to_string(), theirs.to_string());
            return theirs.to_string();
        }
        let hash = self.commit_onto(ref_name, data, vec![ours.to_string(), theirs.to_string()]);
        self.notes.put(hash.clone(), note);
        hash
    }

    /// Commit with a message — the annotated form of [`commit`](Self::commit).
    ///
    /// Returns the version hash exactly as `commit` does. When the content is unchanged the hash
    /// is the same one as before, and the note *replaces* the old one: re-saving an unchanged
    /// document with a new message updates why it looks that way, it does not fork history.
    pub fn commit_with(&mut self, ref_name: &str, data: &[u8], note: Note) -> String {
        let hash = self.commit(ref_name, data);
        self.notes.put(hash.clone(), note);
        hash
    }

    /// Commit only if the content actually differs from what `ref_name` points at.
    ///
    /// `commit` always chains a new [`Version`], because the parent is part of the content hash:
    /// saving identical bytes twice dedups every *chunk* but still records a second version. For
    /// bulk data that is right — each commit is a distinct snapshot in time. For a document
    /// being autosaved it is not: history fills with entries that changed nothing, and the real
    /// edits become impossible to find.
    ///
    /// This is `git commit` declining an empty commit. `None` means nothing changed.
    pub fn commit_if_changed(
        &mut self,
        ref_name: &str,
        data: &[u8],
        note: Note,
    ) -> Option<String> {
        if let Some(head) = self.resolve_ref(ref_name) {
            if self.checkout(&head).is_some_and(|current| current == data) {
                return None;
            }
        }
        Some(self.commit_with(ref_name, data, note))
    }

    /// Attach or replace a version's annotation.
    pub fn annotate(&mut self, version_hash: &str, note: Note) {
        self.notes.put(version_hash.to_string(), note);
    }

    #[must_use]
    pub fn note(&self, version_hash: &str) -> Option<&Note> {
        self.notes.get(&version_hash.to_string())
    }

    /// `git log` — walk a ref's parent chain, newest first.
    ///
    /// The walk is bounded by a seen-set, not by trust: a manifest store assembled from peer
    /// sync ([`register_version`](Self::register_version)) or read off disk could contain a
    /// cycle, and a history view must not hang on one.
    #[must_use]
    pub fn log(&self, ref_name: &str) -> Vec<LogEntry> {
        let Some(head) = self.resolve_ref(ref_name) else {
            return Vec::new();
        };
        self.log_from(&head)
    }

    /// The same walk from an arbitrary version — the history *as of* some point.
    #[must_use]
    pub fn log_from(&self, version_hash: &str) -> Vec<LogEntry> {
        let mut out = Vec::new();
        let mut seen: Store<String, bool> = Store::new();
        let mut cursor = Some(version_hash.to_string());
        while let Some(hash) = cursor {
            if seen.has(&hash) {
                break;
            }
            seen.mark(hash.clone());
            let Some(version) = self.manifests.get(&hash) else {
                break;
            };
            out.push(LogEntry {
                version: hash.clone(),
                parent: version.parent().cloned(),
                total_bytes: version.total_bytes,
                note: self.note(&hash).cloned(),
            });
            // First parent only: a linear log follows the mainline (git's `HEAD^1`).
            cursor = version.parent().cloned();
        }
        out
    }

    /// Reconstruct the bytes for a version — concatenate its chunks in order.
    #[must_use]
    pub fn checkout(&self, version_hash: &str) -> Option<Vec<u8>> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut out = Vec::with_capacity(version.total_bytes);
        let mut buf = Vec::new();
        for h in &version.chunk_hashes {
            if !self.chunks.read_chunk_into(h, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        Some(out)
    }

    /// The exact chunk-level delta between two versions.
    #[must_use]
    pub fn diff(&self, from_hash: &str, to_hash: &str) -> Option<Diff> {
        let from = self.manifests.get(&from_hash.to_string())?;
        let to = self.manifests.get(&to_hash.to_string())?;
        // Set difference over hashtrinity `Store` (O(1) probe membership), not BTreeSet's
        // O(log n): build the `to` side as a set, then scan `from` against it.
        let mut to_set: Store<&String, bool> = Store::new();
        for h in &to.chunk_hashes {
            to_set.mark(h);
        }
        let added: Vec<String> = to.chunk_hashes
            .iter()
            .filter(|h| !from.chunk_hashes.contains(h))
            .cloned()
            .collect();
        let removed: Vec<String> = from.chunk_hashes
            .iter()
            .filter(|h| !to_set.has(h))
            .cloned()
            .collect();
        let shared = from.chunk_hashes.iter().filter(|h| to_set.has(h)).count();
        Some(Diff { added, removed, shared })
    }

    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    #[must_use]
    pub fn resolve_ref(&self, ref_name: &str) -> Option<String> {
        self.refs.get(&ref_name.to_string()).cloned()
    }

    /// Every ref name currently stored — the S3 `ListBuckets`/`ListObjects` primitive. Pure scan
    /// of the `refs` table's keys (the same `Table::keys` the row face already exposes).
    #[must_use]
    pub fn list_refs(&self) -> Vec<String> {
        self.refs.iter().map(|(k, _)| k.to_string()).collect()
    }

    /// Delete a ref (the S3 `DeleteObject` primitive). The version manifest and chunks it pointed
    /// at remain in the store (content-addressed: they might be shared with other refs) — only the
    /// named pointer is removed, so `resolve_ref` returns `None` afterwards.
    pub fn delete_ref(&mut self, ref_name: &str) -> bool {
        self.refs.remove(&ref_name.to_string()).is_some()
    }

    // ── peer-sync primitives ─────────────────────────────────────────────────────────────────
    //
    // `commit`/`checkout`/`diff` above are the LOCAL-only surface. These four methods are the
    // "multi-peer sync, not built this wave" gap this crate's own module doc named — grounded in
    // `Federation.lean`'s `federation_reconstructed` ("the whole state is the tuple of member-
    // projected states — nothing lives above the members"): a federation's shared content is
    // exactly the UNION of every peer's own chunk store, no central authority needed for the data
    // itself. Content-addressing makes that union trivially safe — [`Self::put_chunk`] is the
    // SAME `set`-merge fixed point [`commit`](Self::commit) already uses locally, applied to a
    // chunk that arrived over the wire instead of from local chunking. Native implementation
    // instantiating the cited theorem's abstraction; not itself a new Lean proof.

    /// Store a chunk received from a peer, deduped the same way a local commit's own chunks are
    /// (putting bytes already present is a no-op — the `set`-merge fixed point). Returns the
    /// chunk's hash for the caller to compare against what the peer claimed it was.
    pub fn put_chunk(&mut self, data: &[u8]) -> String {
        self.chunks.put_chunk(data)
    }

    /// Whether every chunk hash in `hashes` is already present locally — a received [`Version`]
    /// manifest is only safe to [`register_version`](Self::register_version) once this is true
    /// for its `chunk_hashes` (otherwise [`checkout`](Self::checkout) would fail partway through
    /// on a chunk nobody's sent yet).
    #[must_use]
    pub fn has_all_chunks(&self, hashes: &[String]) -> bool {
        hashes.iter().all(|h| self.chunks.has_chunk(h))
    }

    /// Register a [`Version`] manifest received from a peer, verifying its CLAIMED hash matches
    /// its actual content (rejecting a corrupted or spoofed manifest — `false`) before advancing
    /// `ref_name` to it. Returns `false` without changing anything if the hash doesn't match, or
    /// if any referenced chunk isn't present yet (see [`has_all_chunks`](Self::has_all_chunks) —
    /// call it first; this method doesn't buffer/retry, it's the caller's job to hold a manifest
    /// until its chunks have all arrived).
    pub fn register_version(&mut self, ref_name: &str, claimed_hash: &str, version: Version) -> bool {
        matches!(
            self.receive(ref_name, claimed_hash, version),
            Received::FastForwarded | Received::AlreadyHave
        )
    }

    /// Accept a peer's version and say what happened to the ref.
    ///
    /// [`register_version`](Self::register_version) used to advance the ref unconditionally,
    /// which meant a peer sending an *older* version silently rewound you — a lost update with
    /// no error anywhere. This is the `git push` rule instead: the manifest is always stored
    /// (it is immutable, content-addressed, and cheap — keeping it is what lets a later
    /// [`merge`](Self::merge) reach it), but the ref only moves forward.
    ///
    /// [`Received::Diverged`] is the case federation cannot resolve by itself: both sides have
    /// commits the other lacks. The caller reconciles the content and calls `merge`.
    pub fn receive(&mut self, ref_name: &str, claimed_hash: &str, version: Version) -> Received {
        if version.content_hash() != claimed_hash {
            return Received::Rejected;
        }
        if !self.has_all_chunks(&version.chunk_hashes) {
            return Received::Rejected;
        }
        self.manifests.put(claimed_hash.to_string(), version);

        let Some(current) = self.resolve_ref(ref_name) else {
            self.refs.put(ref_name.to_string(), claimed_hash.to_string());
            return Received::FastForwarded;
        };
        if current == claimed_hash || self.is_ancestor(claimed_hash, &current) {
            return Received::AlreadyHave;
        }
        if self.is_ancestor(&current, claimed_hash) {
            self.refs.put(ref_name.to_string(), claimed_hash.to_string());
            return Received::FastForwarded;
        }
        Received::Diverged { ours: current, theirs: claimed_hash.to_string() }
    }

    /// The full [`Version`] manifest for a hash, when known — a peer-sync sender reads this to
    /// build the wire message [`register_version`](Self::register_version) expects on the other
    /// end.
    #[must_use]
    pub fn get_version(&self, version_hash: &str) -> Option<&Version> {
        self.manifests.get(&version_hash.to_string())
    }

    /// A chunk's raw bytes, when known locally — a peer-sync sender reads this to broadcast the
    /// chunks a new [`commit`](Self::commit) actually introduced (not the whole chunk store every
    /// time).
    #[must_use]
    pub fn get_chunk_bytes(&self, hash: &str) -> Option<&Vec<u8>> {
        self.chunks.get_chunk(hash)
    }

    /// Whether `hash` is resident in RAM or backed by a file on disk.
    #[must_use]
    pub fn has_chunk(&self, hash: &str) -> bool {
        self.chunks.has_chunk(hash)
    }

    /// Register a chunk as present on disk under `dir` without reading its bytes into RAM.
    /// Startup calls this per file in the chunks directory; reads resolve on demand via
    /// [`read_chunk_into`].
    pub fn mark_backed(&mut self, hash: &str, dir: &std::path::Path) {
        self.chunks.mark_backed(hash, dir);
    }

    /// Read one chunk into `buf`, from RAM if resident and otherwise from its backing file.
    /// Returns `false` when the chunk is neither resident nor backed.
    #[must_use]
    pub fn read_chunk_into(&self, hash: &str, buf: &mut Vec<u8>) -> bool {
        self.chunks.read_chunk_into(hash, buf)
    }

    /// All known chunk hashes (resident + backed, deduped).
    pub fn iter_hashes(&self) -> impl Iterator<Item = &String> {
        self.chunks.iter_hashes()
    }

    // ── peer-first fetch (Mesh-LLM artifact transfer pattern) ─────────────────────────────

    /// Which chunk hashes from `hashes` are not yet present locally — the caller's shopping list
    /// for peer-fetch or an external fallback.
    #[must_use]
    pub fn missing_chunks(&self, hashes: &[String]) -> MissingChunks {
        let mut needed = Vec::new();
        let mut already_have = 0usize;
        for h in hashes {
            if self.chunks.has_chunk(h) {
                already_have += 1;
            } else {
                needed.push(h.clone());
            }
        }
        MissingChunks { needed, already_have }
    }

    /// The full inventory for a version — compact response a peer-fetch handshake returns so the
    /// caller knows what chunks are available from this peer before requesting them.
    #[must_use]
    pub fn get_inventory(&self, version_hash: &str) -> Option<PeerInventory> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut available = Vec::with_capacity(version.chunk_hashes.len());
        for h in &version.chunk_hashes {
            if self.chunks.has_chunk(h) {
                available.push(h.clone());
            }
        }
        Some(PeerInventory {
            version_hash: version_hash.to_string(),
            chunk_hashes: available,
            total_bytes: version.total_bytes,
        })
    }

    /// Peer-first artifact transfer: try fetching each missing chunk from a peer-provided source
    /// via `peer_get` (a closure the caller wires to transport/crate::get), falling back to
    /// `external_get` for any chunk the peer doesn't have.
    ///
    /// Ported from Mesh-LLM's `MESH_LLM_ARTIFACT_TRANSFER`: workers fetch missing package
    /// artifacts from the coordinating mesh node before falling back to normal resolution.
    /// The closure shape keeps this module transport-agnostic (no direct dep on `crate::get`).
    #[cfg(feature = "native")]
    pub async fn peer_fetch<FPeer, FExt, FutP, FutE>(
        &mut self,
        version_hash: &str,
        peer_base_url: &str,
        peer_get: FPeer,
        external_get: FExt,
    ) -> bedrock_http::Result<()>
    where
        FPeer: Fn(String) -> FutP,
        FExt: Fn(String) -> FutE,
        FutP: Future<Output = bedrock_http::Result<Vec<u8>>>,
        FutE: Future<Output = bedrock_http::Result<Vec<u8>>>,
    {
        let version = self.manifests.get(&version_hash.to_string())
            .ok_or_else(|| bedrock_http::Error::Parse(format!("unknown version: {version_hash}")))?
            .clone();
        let missing = self.missing_chunks(&version.chunk_hashes);
        if missing.needed.is_empty() {
            return Ok(());
        }
        for hash in &missing.needed {
            let peer_url = format!("{peer_base_url}/chunks/{hash}");
            let chunk_bytes = match peer_get(peer_url).await {
                Ok(data) => {
                    let actual = to_hex(&blake3(&data));
                    if actual != *hash {
                        return Err(bedrock_http::Error::Parse(format!(
                            "peer chunk hash mismatch: expected {hash}, got {actual}"
                        )));
                    }
                    data
                }
                Err(_) => {
                    let ext_url = format!("{peer_base_url}/external/{hash}");
                    external_get(ext_url).await?
                }
            };
            self.put_chunk(&chunk_bytes);
        }
        Ok(())
    }
}

// -- sangdb-core/src/lib.rs:6620-7116 - VERBATIM (`lorelake/persist.rs`, merged in).
// Lifted for RESULT.md section 12 to measure what wiring `seal_to_dir` into the S3
// face's write path COSTS. The face itself is unchanged and still never calls these;
// the wiring lives in my server binary, not in sangdb's code. The module's own
// `#[cfg(test)] mod lorelake_persist_tests` (7118+) is not lifted.
// ══════════════ lorelake/persist.rs, merged in — one item, not two ══════════════

// The lake on disk — history that survives a restart.
//
// [`Lorelake`] is chunks + manifests + refs held in memory. That gives full version history
// *within* a process and none across one: a fresh lake at boot has no past, so every restart
// was a fresh repository with one commit. This module is the missing half.
//
// ## The layout is git's, for git's reason
// ```text
// <dir>/
//   chunks/<aa>/<rest>   raw chunk bytes, named by BLAKE3
//   manifests            hash \t parent \t total_bytes \t chunk,chunk,chunk
//   refs                 name \t hash
//   notes                hash \t timestamp \t author \t message
// ```
// Chunks are content-addressed, so writing one is idempotent and a seal only writes chunks not
// already on disk. Editing one page in a large workspace therefore costs a few new chunk files,
// not a rewrite — the same property that makes the line-oriented snapshot format worth having
// ([`crate::techdocs::snapshot`]), carried through to storage.
//
// The two-character prefix directory is not decoration: a flat directory of tens of thousands
// of entries is slow to list on most filesystems, which is exactly why git shards its objects.
//
// ## Concurrency
// No lock, and it does not need one to be *safe*. Chunks are content-addressed, so two writers
// producing the same chunk write identical bytes; manifests are immutable and keyed by their own
// content hash; the index files go through temp-then-rename under distinct per-process temp
// names, so a rename is atomic and the loser of a race simply loses it.
//
// What concurrency costs you is at the **ref** layer, and it is not a torn file — it is a lost
// update on a mutable pointer, the same thing git rejects as a non-fast-forward push. The answer
// is [`Lorelake::receive`] (which refuses to rewind a ref and reports
// [`Received::Diverged`](Received::Diverged)) plus [`Lorelake::merge`], not a mutex.

use std::collections::BTreeMap;

/// What a seal actually wrote — the number that tells you dedup is working.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealReport {
    /// Chunks written this time (absent from disk before).
    pub chunks_written: usize,
    /// Chunks already on disk and skipped.
    pub chunks_skipped: usize,
    /// Versions in the index after the union — ours plus whatever else was already there.
    pub versions: usize,
    pub refs: usize,
    pub bytes_written: usize,
    /// Refs where the directory was already ahead of us; disk was left alone.
    pub refs_behind: usize,
    /// Refs where neither side descends from the other. Disk was left alone; resolving needs
    /// [`Lorelake::merge`](Lorelake::merge) with reconciled content.
    pub refs_diverged: Vec<RefDivergence>,
}

/// A ref where the sealing process and the directory disagree, with neither descending from the
/// other. Reported rather than resolved: reconciling needs document content, which this layer
/// does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefDivergence {
    pub name: String,
    pub ours: String,
    pub theirs: String,
}

/// Encode a version's TOC into ONE tab-safe field: segments comma-separated, a segment's fields
/// colon-separated. Hex hashes and decimal numbers contain neither character, so there is nothing
/// to escape. A version with no co-located indexes writes an empty field, and the whole line is
/// then byte-identical to the pre-TOC form apart from one trailing tab.
fn encode_toc(toc: &[IndexSegment]) -> String {
    toc.iter()
        .map(|s| {
            format!(
                "{}:{}:{}:{}:{}:{}:{}",
                s.kind.tag(),
                s.hash,
                s.offset,
                s.len,
                s.zone.min,
                s.zone.max,
                s.zone.rows
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The inverse. A malformed segment is skipped rather than fatal, matching the surrounding
/// "a bad line is skipped, not an error" rule — and a dropped segment costs a prune opportunity,
/// never correctness, since a face's segments merge order-free.
fn decode_toc(field: &str) -> Vec<IndexSegment> {
    let mut out = Vec::new();
    for entry in field.split(',').filter(|s| !s.is_empty()) {
        let f: Vec<&str> = entry.split(':').collect();
        if f.len() != 7 {
            continue;
        }
        let Some(kind) = f[0].chars().next().and_then(IndexKind::from_tag) else {
            continue;
        };
        let (Ok(offset), Ok(len), Ok(min), Ok(max), Ok(rows)) =
            (f[2].parse(), f[3].parse(), f[4].parse(), f[5].parse(), f[6].parse())
        else {
            continue;
        };
        out.push(IndexSegment { kind, hash: f[1].to_string(), offset, len, zone: PartitionStats { min, max, rows } });
    }
    out
}

/// Parse the on-disk manifest index. A malformed line is skipped, not fatal.
fn read_manifests(path: &Path) -> io::Result<BTreeMap<String, Version>> {
    let mut out = BTreeMap::new();
    if !path.exists() {
        return Ok(out);
    }
    for line in std::fs::read_to_string(path)?.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        out.insert(
            f[0].to_string(),
            Version {
                chunk_hashes: if f[3].is_empty() {
                    Vec::new()
                } else {
                    f[3].split(',').map(str::to_string).collect()
                },
                parents: if f[1].is_empty() {
                    Vec::new()
                } else {
                    f[1].split(',').map(str::to_string).collect()
                },
                total_bytes: f[2].parse().unwrap_or(0),
                // A `manifests` file written before the TOC existed has four fields; it loads as a
                // version with no co-located indexes, which hashes exactly as it always did.
                toc: f.get(4).map_or_else(Vec::new, |t| decode_toc(t)),
            },
        );
    }
    Ok(out)
}

fn read_refs(path: &Path) -> io::Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    if !path.exists() {
        return Ok(out);
    }
    for line in std::fs::read_to_string(path)?.lines() {
        if let Some((name, hash)) = line.split_once('\t') {
            out.insert(unesc(name), hash.to_string());
        }
    }
    Ok(out)
}

fn read_notes(path: &Path) -> io::Result<BTreeMap<String, Note>> {
    let mut out = BTreeMap::new();
    if !path.exists() {
        return Ok(out);
    }
    for line in std::fs::read_to_string(path)?.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        out.insert(
            f[0].to_string(),
            Note {
                timestamp: f[1].parse().unwrap_or(0),
                author: unesc(f[2]),
                message: unesc(f[3]),
            },
        );
    }
    Ok(out)
}

/// [`Lorelake::is_ancestor`](Lorelake::is_ancestor) over a bare manifest map — the seal
/// needs it against the *union* of memory and disk, which is not a `Lorelake` yet.
/// The shared ancestry BFS: is `ancestor` reachable from `descendant` by walking parents?
///
/// Follows *every* parent, not just the first, so a merge's second lineage counts as
/// ancestry — otherwise re-receiving a branch you already merged would look like divergence
/// forever. This is the one implementation of the walk (previously two: this one over a bare
/// `BTreeMap`, and `Lorelake::is_ancestor` over its own store, same loop twice). The
/// manifest lookup is a closure so both callers — a `BTreeMap` and a `Store` — reuse it.
/// The seen-set is a hashtrinity `Store` too: `mark`/`has` are O(1) probe operations, not
/// BTreeSet's O(log n) — the walk on a wide history is probe-bound, and this keeps it there.
pub(crate) fn is_ancestor_in(
    parents_of: impl Fn(&str) -> Option<Vec<String>>,
    ancestor: &str,
    descendant: &str,
) -> bool {
    let mut seen: Store<String, bool> = Store::new();
    let mut stack = vec![descendant.to_string()];
    while let Some(hash) = stack.pop() {
        if hash == ancestor {
            return true;
        }
        if seen.has(&hash) {
            continue;
        }
        seen.mark(hash.clone());
        if let Some(parents) = parents_of(&hash) {
            stack.extend(parents);
        }
    }
    false
}

fn chunk_path(dir: &Path, hash: &str) -> PathBuf {
    // A hash shorter than the prefix cannot come from BLAKE3, but a hand-edited directory could
    // produce one; bucket it rather than panicking on a slice.
    if hash.len() > 2 {
        dir.join("chunks").join(&hash[..2]).join(&hash[2..])
    } else {
        dir.join("chunks").join("__").join(hash)
    }
}

/// Escape a field so it cannot break the tab-separated record. Shared strict form
/// (`crate::http_helpers::tsv_escape`) — the previous local copy omitted `\r`, disagreeing
/// with `techdocs_snapshot`'s, so a carriage return in a field was ambiguous across formats.
/// Escape a TSV field. Three copies existed (`techdocs_snapshot`, `lorelake::persist`,
/// `techdocs_app`) and disagreed by one character: snapshot escaped `\r`, the other two
/// did not. Two formats that must agree about what a tab/newline means cannot disagree
/// about a carriage return. The shared form is the *strict* one — a raw `\r` in a
/// tab-separated value is as ambiguous as a raw `\t`, so it is escaped too. Fields written
/// by any module round-trip through any other module's reader.
pub fn tsv_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// The inverse of [`tsv_escape`]: `\t`/`\n`/`\r`/`\\` back to their literals.
pub fn tsv_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

pub use tsv_escape as esc;
pub use tsv_unescape as unesc;

/// Write, then rename. A crash mid-write leaves the previous file intact rather than a truncated
/// index pointing at chunks it can no longer enumerate.
///
/// The temp name carries the pid: a fixed `manifests.tmp` meant two processes sealing the same
/// directory clobbered each other's half-written file and then renamed it into place, which is
/// the one way this store could genuinely be corrupted. With distinct temp names each rename is
/// atomic and the loser simply loses the race — last writer wins, nothing is torn.
fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, contents.as_bytes())?;
    std::fs::rename(&tmp, path)
}

/// Persist the whole lake under `dir`, creating it if needed.
///
/// Incremental in the chunks (the bulk) and full-rewrite in the three index files (small, and a
/// rewrite is what makes them atomic).
pub fn seal_to_dir(lake: &Lorelake, dir: &Path) -> io::Result<SealReport> {
    std::fs::create_dir_all(dir.join("chunks"))?;
    let mut report = SealReport::default();

    for (hash, bytes) in lake.chunks.chunks.iter() {
        let hash = hash.to_string();
        let path = chunk_path(dir, &hash);
        if path.exists() {
            report.chunks_skipped += 1;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, bytes)?;
        report.chunks_written += 1;
        report.bytes_written += bytes.len();
    }

    // ── the index files: union with disk, never overwrite ──────────────────────────────────
    //
    // A seal used to write the full index from memory, which made a shared directory unusable as
    // a transport: writer B, which loaded before writer A committed, would seal and *erase* A's
    // manifest entries. The chunks survived — they are additive — but the history did not.
    //
    // Manifests are immutable and content-addressed, so their union is trivially correct: two
    // writers holding the same hash hold the same bytes. That makes a shared filesystem a real
    // federation transport with no protocol at all.

    let mut manifests: BTreeMap<String, Version> = read_manifests(&dir.join("manifests"))?;
    for (hash, version) in lake.manifests.iter() {
        manifests.insert(hash.to_string(), version.clone());
    }
    let mut manifest_text = String::new();
    for (hash, version) in &manifests {
        manifest_text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            hash,
            // Comma-separated; a single parent writes exactly as it did before, so an existing
            // `manifests` file keeps loading.
            version.parents.join(","),
            version.total_bytes,
            version.chunk_hashes.join(","),
            // The TOC is the fifth field and the last one, so a reader that only knows four
            // (`f.len() < 4` above) still parses the line and simply ignores the tail.
            encode_toc(&version.toc)
        ));
        report.versions += 1;
    }
    write_atomic(&dir.join("manifests"), &manifest_text)?;

    // Refs are the one mutable layer, so they get the fast-forward rule rather than a blind
    // write. Ours wins only when it descends from what is on disk; when neither descends from
    // the other the *disk* is left alone and the divergence is reported, because silently
    // overwriting is precisely the lost update this whole design exists to prevent.
    let mut refs: BTreeMap<String, String> = read_refs(&dir.join("refs"))?;
    for (name, hash) in lake.refs.iter() {
        let name = name.to_string();
        let ours = hash.clone();
        match refs.get(&name) {
            None => {
                refs.insert(name, ours);
            }
            Some(theirs) if *theirs == ours => {}
            Some(theirs) => {
                let parents_of = |h: &str| manifests.get(h).map(|v| v.parents.clone());
                if is_ancestor_in(parents_of, theirs, &ours) {
                    refs.insert(name, ours);
                } else if is_ancestor_in(
                    |h: &str| manifests.get(h).map(|v| v.parents.clone()),
                    &ours,
                    theirs,
                ) {
                    // Disk is ahead of us — leave it, and let a reload pick their work up.
                    report.refs_behind += 1;
                } else {
                    report.refs_diverged.push(RefDivergence {
                        name: name.clone(),
                        ours,
                        theirs: theirs.clone(),
                    });
                }
            }
        }
    }
    let mut refs_text = String::new();
    for (name, hash) in &refs {
        refs_text.push_str(&format!("{}\t{}\n", esc(name), hash));
        report.refs += 1;
    }
    write_atomic(&dir.join("refs"), &refs_text)?;

    // Notes are annotations, and `annotate` already replaces — so in-memory wins per hash, and
    // a note only this process knows about is preserved rather than dropped.
    let mut notes: BTreeMap<String, Note> = read_notes(&dir.join("notes"))?;
    for (hash, note) in lake.notes.iter() {
        notes.insert(hash.to_string(), note.clone());
    }
    let mut notes_text = String::new();
    for (hash, note) in &notes {
        notes_text.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            hash,
            note.timestamp,
            esc(&note.author),
            esc(&note.message)
        ));
    }
    write_atomic(&dir.join("notes"), &notes_text)?;

    Ok(report)
}

/// Read a lake back. `Ok(None)` when `dir` holds no lake yet — first run, not an error.
///
/// A manifest referencing a chunk that is not on disk is dropped rather than loaded: a version
/// that cannot be checked out is worse than one that is absent, because it appears in the history
/// as a restorable point and then fails when someone tries. Refs pointing at a dropped version
/// are dropped with it.
pub fn load_from_dir(
    min_size: usize,
    avg_size: usize,
    max_size: usize,
    dir: &Path,
) -> io::Result<Option<Lorelake>> {
    let manifests_path = dir.join("manifests");
    if !manifests_path.exists() {
        return Ok(None);
    }

    let mut chunks = ChunkStore::new();
    let chunks_dir = dir.join("chunks");
    if chunks_dir.exists() {
        for bucket in std::fs::read_dir(&chunks_dir)? {
            let bucket = bucket?;
            if !bucket.file_type()?.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(bucket.path())? {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                // INDEX, do not read. This used to `fs::read` every chunk into RAM, so opening a
                // lake cost memory proportional to the corpus — fine at 9.3 GB, impossible at the
                // 836 GB / 819,759-object scale we actually have. Registering the hash is O(1) and
                // byte-free; `ChunkStore::read_chunk_into` fetches the bytes at their coordinate
                // when a read asks for them, and re-hashes THERE — so the "don't trust the
                // filename" guarantee is kept, just paid per read instead of per startup.
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let hash = format!("{}{}", bucket.file_name().to_string_lossy(), name);
                chunks.mark_backed(&hash, dir);
            }
        }
    }

    let mut manifests: Store<String, Version> = Store::new();
    let mut kept: Vec<String> = Vec::new();
    for (hash, version) in read_manifests(&manifests_path)? {
        // DATA chunks only, deliberately. A version whose data cannot be reassembled is worse than
        // one that is absent; a version whose *index segment* bytes are missing is not — the TOC's
        // zone maps are in the manifest, so pruning still works and only a segment that survives
        // the prune has to be fetched. Dropping the version there would throw away a usable
        // artifact to protect a derived, re-derivable one.
        if version.chunk_hashes.iter().any(|h| !chunks.has_chunk(h)) {
            continue;
        }
        kept.push(hash.clone());
        manifests.put(hash, version);
    }

    let mut refs: Store<String, String> = Store::new();
    for (name, hash) in read_refs(&dir.join("refs"))? {
        if kept.iter().any(|k| *k == hash) {
            refs.put(name, hash);
        }
    }

    let mut notes: Store<String, Note> = Store::new();
    for (hash, note) in read_notes(&dir.join("notes"))? {
        notes.put(hash, note);
    }

    Ok(Some(Lorelake {
        chunk_size: (min_size, avg_size, max_size),
        chunks,
        manifests,
        refs,
        notes,
        rows: Table::new(),
        edges: Table::new(),
        posting: Table::new(),
        counts: Table::new(),
        log: crate::Log::new(),
    }))
}

/// Load if present, else an empty lake. The call a service actually wants at boot.
pub fn open(
    min_size: usize,
    avg_size: usize,
    max_size: usize,
    dir: &Path,
) -> io::Result<Lorelake> {
    Ok(load_from_dir(min_size, avg_size, max_size, dir)?
        .unwrap_or_else(|| Lorelake::new(min_size, avg_size, max_size)))
}

/// History for a ref, as a plain list — what a `/history` endpoint serves.
pub fn history(lake: &Lorelake, ref_name: &str) -> Vec<LogEntry> {
    lake.log(ref_name)
}

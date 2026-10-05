//! The SangStore engine: an in-memory MVCC map with a write-ahead log and a compacted base file.
//!
//! # What this is
//!
//! SangStore is the storage engine behind the [`super::SangStoreDatabaseDriver`]. It is deliberately
//! the smallest thing that can satisfy UniversalDB's contract, which is the contract FoundationDB
//! defines and which the shared [`crate::conflict_tracker`] already implements:
//!
//! 1. A point-in-time read view pinned for the lifetime of one UDB transaction.
//! 2. Ordered iteration for point gets, key selectors and forward/reverse range reads with a row
//!    limit and a byte budget.
//! 3. A transaction's mutations applied as one atomic batch, with read-your-writes *inside* the batch:
//!    an atomic op reads the value as earlier ops in the same batch left it, and `clear_range` also
//!    clears keys the same batch set.
//! 4. Durability across process death.
//! 5. `checkpoint(path)`.
//! 6. An approximate range size.
//!
//! Conflict resolution is **not** here. It is `TransactionConflictTracker`, shared with the RocksDB
//! and Postgres drivers, exactly as it is for RocksDB.
//!
//! # In-memory model
//!
//! ```text
//! data: BTreeMap<Vec<u8>, Chain>
//! Chain = [(commit_version: u64, Option<Arc<[u8]>>), ...]   // ascending by version
//! ```
//!
//! `None` is a tombstone. A read at version `V` sees the newest entry whose `commit_version <= V`; if
//! that entry is a tombstone, or there is no such entry, the key is absent. The latest committed
//! version is `State::version`. One `parking_lot::RwLock` guards `State`; guards are only ever held
//! for short synchronous sections and never across an `.await`.
//!
//! # On-disk layout
//!
//! ```text
//! <dir>/LOCK          the directory lock, holding the writer's pid
//! <dir>/base.sang     the compacted snapshot, written only by compaction and by checkpoint
//! <dir>/wal.log       the write-ahead log
//! ```
//!
//! ## `base.sang`
//!
//! ```text
//! magic    8 bytes   b"SANGSTR1"
//! version  u64 LE    the version this snapshot contains
//! n        u64 LE    number of live entries
//! entries  n *       [u32 LE klen][key][u32 LE vlen][value]
//! crc32    u32 LE    CRC-32 (IEEE, reflected) over every byte above
//! ```
//!
//! Only keys live at `version` appear. Compaction writes `base.sang.tmp` and renames it over
//! `base.sang`, which is atomic on POSIX, so `base.sang` is never observed half-written.
//!
//! ## `wal.log`
//!
//! A sequence of framed records, each:
//!
//! ```text
//! [u32 LE payload_len][u32 LE crc32 of payload][payload]
//! ```
//!
//! and each payload:
//!
//! ```text
//! version  u64 LE
//! n        u32 LE
//! ops      n *     [u8 tag (0 = put, 1 = delete)][u32 LE klen][key]
//!                 put records then carry [u32 LE vlen][value]
//! ```
//!
//! ## Recovery
//!
//! Open loads `base.sang` if present, then replays `wal.log`, skipping any record whose version is at
//! or below the base version, and stops at the first torn or bad-CRC record, truncating the file
//! there. That makes every prefix of the log recoverable and gives the torn-tail property: cutting
//! the last record at *any* byte offset recovers to the state before that record.
//!
//! A crash between the compaction rename and the WAL truncate is harmless for the same reason: the
//! surviving WAL records are all at or below the new base version, so replay skips them.
//!
//! ## Durability
//!
//! Records are written to the OS with no `fsync` unless the store was opened with
//! [`StoreOptions::sync_on_commit`], which is the same default RocksDB's `WriteOptions::default()`
//! gives. Process death is therefore survivable; machine death is not, unless sync is on.
//!
//! # Known limits (deliberate, for the first cut)
//!
//! - **RAM-resident.** The whole live set lives in memory. Values are shared `Arc<[u8]>` across
//!   versions so an in-place rewrite costs one new buffer, not a second copy.
//! - **Single process.** A `LOCK` file with the writer's pid; see [`Store::open`] for how a stale
//!   lock is handled.
//! - **Compaction under the write lock.** A full rewrite of the live set blocks commits and readers
//!   for its duration. It only runs once the WAL exceeds `max(64 MiB, live bytes)`, so the cost is
//!   amortised, but a large database will feel it.
//! - **One GC per commit, over the keys the commit touched.** Untouched chains keep their history
//!   until they are next written, so a key written once and never again is never collected.

use std::{
	collections::{BTreeMap, Bound, btree_map},
	fs::{File, OpenOptions},
	io::Write,
	path::{Path, PathBuf},
	sync::{
		Arc, OnceLock,
		atomic::{AtomicIsize, Ordering},
	},
};

use anyhow::{Context, Result, bail};
use parking_lot::{Mutex, RwLock, RwLockWriteGuard};

/// Magic at the head of `base.sang`.
const BASE_MAGIC: &[u8; 8] = b"SANGSTR1";
/// Magic at the head of `LOCK`.
const LOCK_MAGIC: &[u8; 8] = b"SANGSTRL";

/// `Mutation::Put`.
const TAG_PUT: u8 = 0;
/// `Mutation::Delete`.
const TAG_DELETE: u8 = 1;

/// The WAL is compacted once it exceeds this, unless the live set is larger.
const MIN_COMPACTION_WAL_BYTES: u64 = 64 * 1024 * 1024;

/// One resolved key change produced by a commit.
#[derive(Clone, Debug)]
pub enum Mutation {
	Put {
		key: Vec<u8>,
		value: Arc<[u8]>,
	},
	Delete {
		key: Vec<u8>,
	},
}

/// Everything needed to take one applied mutation back off a chain.
struct Undo {
	key: Vec<u8>,
	/// The chain's last entry before the mutation. `None` means the key had no chain at all, so undo
	/// removes it entirely.
	previous: Option<(u64, Option<Arc<[u8]>>)>,
	/// What this mutation added to `live_bytes`, so undo subtracts the same amount.
	delta: isize,
}

/// Ascending by version. `None` is a tombstone.
type Chain = Vec<(u64, Option<Arc<[u8]>>)>;

struct State {
	data: BTreeMap<Vec<u8>, Chain>,
	version: u64,
}

impl State {
	/// The value of `chain` as of `version`, if it exists then.
	fn live(chain: &Chain, version: u64) -> Option<&[u8]> {
		match chain.binary_search_by(|(v, _)| (*v).cmp(&version)) {
			Ok(index) => chain[index].1.as_deref(),
			Err(0) => None,
			Err(index) => chain[index - 1].1.as_deref(),
		}
	}

	fn get(&self, key: &[u8], version: u64) -> Option<&[u8]> {
		let chain = self.data.get(key)?;
		Self::live(chain, version)
	}

	/// Approximate bytes of live keys and values, used to size the compaction threshold.
	fn live_size(&self) -> u64 {
		self.data
			.iter()
			.map(|(key, chain)| {
				let value_len = match Self::live(chain, self.version) {
					Some(value) => value.len(),
					None => 0,
				};
				(key.len() + value_len) as u64
			})
			.sum()
	}
}

/// The WAL file plus its length, so the compaction threshold does not stat it on every commit.
struct Wal {
	file: File,
	len: u64,
}

struct Inner {
	dir: PathBuf,
	state: RwLock<State>,
	/// Live snapshot versions and how many snapshots hold each. A snapshot deregisters on drop.
	snapshots: RwLock<BTreeMap<u64, usize>>,
	wal: Mutex<Wal>,
	/// Key plus value bytes currently live. Maintained incrementally by [`Inner::apply`] so the
	/// compaction threshold is not an O(n) walk per commit.
	live_bytes: AtomicIsize,
	sync_on_commit: bool,
}

impl Inner {
	/// Apply `mutations` at `version`, returning the undo log: for each touched key, the chain's last
	/// entry before the op and the `live_bytes` delta, so a failed WAL append can roll the batch back
	/// exactly.
	fn apply(&self, state: &mut State, version: u64, mutations: &[Mutation]) -> Vec<Undo> {
		let mut undo = Vec::with_capacity(mutations.len());

		for mutation in mutations {
			let (key, incoming) = match mutation {
				Mutation::Put { key, value } => (key, Some(value.clone())),
				Mutation::Delete { key } => (key, None),
			};

			let chain = state.data.entry(key.clone()).or_default();
			undo.push(Undo {
				key: key.clone(),
				previous: chain.last().cloned(),
				delta: live_bytes_delta(chain, key, incoming.as_deref()),
			});

			// A chain must never hold two entries at one version: reads resolve a version by binary
			// search over the chain, and on duplicates the search may return either one, so a batch
			// that wrote a key twice could read back the older value. The batch is coalesced before it
			// gets here, so this only fires if a caller hands `apply_mutations` a raw batch; replacing
			// in place is the safe reading either way.
			if chain.last().is_some_and(|entry| entry.0 == version) {
				chain.last_mut().expect("checked above").1 = incoming;
			} else {
				chain.push((version, incoming));
			}
		}

		for entry in &undo {
			self.live_bytes.fetch_add(entry.delta, Ordering::Relaxed);
		}

		undo
	}

	/// The live-key bookkeeping one mutation moves `live_bytes` by.
	fn live_bytes_delta(chain: &Chain, key: &[u8], incoming: Option<&[u8]>) -> isize {
		// The value live *before* this batch, which is the newest entry below the version this batch
		// writes at.
		let was_live = State::live(chain, chain.last().map_or(0, |entry| entry.0)).map(<[u8]>::len);

		match (was_live, incoming) {
			// Live before and after: only the value length moves.
			(Some(previous), Some(value)) => value.len() as isize - previous as isize,
			// Became live, from absent or from a tombstone.
			(None, Some(value)) => (key.len() + value.len()) as isize,
			// Stopped being live.
			(Some(previous), None) => -((key.len() + previous) as isize),
			// Was not live and still is not.
			(None, None) => 0,
		}
	}

	fn undo(&self, state: &mut State, undo: &[Undo]) {
		for entry in undo.iter().rev() {
			let Some(chain) = state.data.get_mut(&entry.key) else {
				continue;
			};

			chain.pop();
			if let Some(previous) = &entry.previous {
				chain.push(previous.clone());
			}
			if chain.is_empty() {
				state.data.remove(&entry.key);
			}

			self.live_bytes.fetch_sub(entry.delta, Ordering::Relaxed);
		}
	}

	fn append_wal(&self, version: u64, mutations: &[Mutation]) -> Result<()> {
		if mutations.is_empty() {
			return Ok(());
		}

		let mut payload = Vec::new();
		payload.extend_from_slice(&version.to_le_bytes());
		payload.extend_from_slice(&(mutations.len() as u32).to_le_bytes());

		for mutation in mutations {
			match mutation {
				Mutation::Put { key, value } => {
					payload.push(TAG_PUT);
					payload.extend_from_slice(&(key.len() as u32).to_le_bytes());
					payload.extend_from_slice(key);
					payload.extend_from_slice(&(value.len() as u32).to_le_bytes());
					payload.extend_from_slice(value);
				}
				Mutation::Delete { key } => {
					payload.push(TAG_DELETE);
					payload.extend_from_slice(&(key.len() as u32).to_le_bytes());
					payload.extend_from_slice(key);
				}
			}
		}

		let mut frame = Vec::with_capacity(payload.len() + 8);
		frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
		frame.extend_from_slice(&crc32(&payload).to_le_bytes());
		frame.extend_from_slice(&payload);

		let mut wal = self.wal.lock();
		wal.file
			.write_all(&frame)
			.context("failed to append to sangstore write-ahead log")?;
		if self.sync_on_commit {
			wal.file
				.sync_data()
				.context("failed to sync sangstore write-ahead log")?;
		}
		wal.len += frame.len() as u64;

		Ok(())
	}
}

impl Drop for Inner {
	fn drop(&mut self) {
		// The last handle to the directory is going away, so release it for the next process.
		let _ = std::fs::remove_file(self.dir.join("LOCK"));
	}
}

/// Open-time knobs.
#[derive(Clone, Copy, Debug)]
pub struct StoreOptions {
	/// `fsync` every WAL append. Off by default, matching RocksDB's `WriteOptions::default()`.
	pub sync_on_commit: bool,
}

impl Default for StoreOptions {
	fn default() -> Self {
		Self {
			sync_on_commit: false,
		}
	}
}

/// The engine. Cheap to clone; every clone shares one directory, one lock and one state.
#[derive(Clone)]
pub struct Store {
	inner: Arc<Inner>,
}

/// A point-in-time read view. Reads see the newest entry at or below `version`; a commit landing
/// after this was taken is invisible to it until it is dropped.
pub struct Snapshot {
	store: Store,
	version: u64,
}

impl Snapshot {
	pub fn version(&self) -> u64 {
		self.version
	}

	/// The store this view reads from.
	pub fn store(&self) -> &Store {
		&self.store
	}
}

impl Drop for Snapshot {
	fn drop(&mut self) {
		let mut snapshots = self.store.inner.snapshots.write();
		if let Some(count) = snapshots.get_mut(&self.version) {
			*count -= 1;
			if *count == 0 {
				snapshots.remove(&self.version);
			}
		}
	}
}

/// One fetch of a range scan.
pub struct ScanResult {
	/// Rows in scan order, ascending or descending to match `reverse`.
	pub rows: Vec<(Vec<u8>, Vec<u8>)>,
	/// Set when the scan stopped on the row limit or the byte budget rather than at the end of the
	/// range, so the caller knows the iterator was parked on a row it has not seen.
	pub more: bool,
	/// The last key the store returned, which is what pagination advances from.
	pub last_key: Option<Vec<u8>>,
}

/// The write side of a commit: a view that reads its own writes.
///
/// The view never touches the state directly — every write goes to `batch` and `mutations` — so it
/// borrows the state immutably. That is what lets [`Store::preview`] hand one out under a *read* lock,
/// which is how a driver resolves a batch before the async conflict check and then applies the
/// resolved mutations verbatim.
pub struct CommitView<'a> {
	state: &'a State,
	/// The version this batch will commit at. Not yet visible in `state`.
	version: u64,
	/// Keys this batch has written, so a later op in the same batch reads what an earlier one left.
	/// One final value per key, which is also what makes `take_mutations` a coalescing operation
	/// rather than a replay of the caller's op list.
	batch: BTreeMap<Vec<u8>, Option<Arc<[u8]>>>,
}

impl CommitView<'_> {
	/// The value of `key` including this batch's own writes.
	pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
		if let Some(pending) = self.batch.get(key) {
			return pending.as_deref();
		}

		// The batch has not been applied yet, so the latest committed version is one below this
		// batch's own.
		self.state.get(key, self.version - 1)
	}

	/// Keys live in `[begin, end)`, including this batch's own writes, in ascending order.
	pub fn scan_range(&self, begin: &[u8], end: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
		let mut rows = Vec::new();

		for (key, chain) in self
			.state
			.data
			.range::<[u8], _>((Bound::Included(begin), Bound::Excluded(end)))
		{
			if let Some(value) = State::live(chain, self.version - 1) {
				rows.push((key.clone(), value.to_vec()));
			}
		}

		for (key, value) in self
			.batch
			.range::<[u8], _>((Bound::Included(begin), Bound::Excluded(end)))
		{
			if let Some(value) = value {
				rows.push((key.clone(), value.to_vec()));
			}
		}

		rows.sort_by(|a, b| a.0.cmp(&b.0));
		rows
	}

	pub fn put(&mut self, key: &[u8], value: &[u8]) {
		let value: Arc<[u8]> = Arc::from(value);
		self.batch.insert(key.to_vec(), Some(value));
	}

	pub fn delete(&mut self, key: &[u8]) {
		self.batch.insert(key.to_vec(), None);
	}

	/// The batch collapsed to one final mutation per key, in ascending key order.
	///
	/// Coalescing here rather than turning each op into its own mutation matters for two reasons. The
	/// WAL record is smaller, and — the reason it is load-bearing — a chain can never hold two
	/// entries at the same version. Reads resolve a version by binary search over the chain, and on
	/// duplicates the search may return either entry, so a batch that wrote one key twice could read
	/// back the older value.
	pub fn take_mutations(&mut self) -> Vec<Mutation> {
		self.batch
			.iter()
			.map(|(key, value)| match value {
				Some(value) => Mutation::Put {
					key: key.clone(),
					value: value.clone(),
				},
				None => Mutation::Delete { key: key.clone() },
			})
			.collect()
	}

	/// Clear every key in `[begin, end)`, including keys this batch set earlier.
	pub fn clear_range(&mut self, begin: &[u8], end: &[u8]) {
		for (key, _) in self.scan_range(begin, end) {
			self.delete(&key);
		}
	}
}

impl Store {
	/// Open, creating the directory if it does not exist, taking the directory lock, and recovering
	/// from `base.sang` + `wal.log`.
	///
	/// The lock is a `LOCK` file created with an exclusive create. If it already exists this reads the
	/// pid it names; if that process is gone the lock is stale, so it is removed and the create is
	/// retried once. Staleness is decided from `/proc`, so it is Linux-only; on any other platform a
	/// leftover lock has to be removed by hand.
	pub fn open(dir: impl Into<PathBuf>) -> Result<Store> {
		Store::open_with_options(dir, StoreOptions::default())
	}

	/// See [`Store::open`].
	pub fn open_with_options(dir: impl Into<PathBuf>, options: StoreOptions) -> Result<Store> {
		let dir = dir.into();
		std::fs::create_dir_all(&dir).context("failed to create sangstore directory")?;

		acquire_lock(&dir)?;

		let mut state = State {
			data: BTreeMap::new(),
			version: 0,
		};
		if let Some(base) = load_base(&dir)? {
			state = base;
		}
		replay_wal(&dir, &mut state)?;

		let live_bytes = state.live_size();

		let wal_path = dir.join("wal.log");
		// `append(true)` is load-bearing, not a convenience. A fresh `File` starts its cursor at
		// offset 0, and nothing here ever seeks to the end, so without `O_APPEND` the first commit
		// after a reopen would write over the beginning of the existing log — destroying committed
		// records and leaving `Wal::len` describing bytes that are no longer the ones on disk.
		let file = OpenOptions::new()
			.create(true)
			.read(true)
			.append(true)
			.open(&wal_path)
			.context("failed to open sangstore write-ahead log")?;
		let len = file
			.metadata()
			.context("failed to stat sangstore write-ahead log")?
			.len();

		Ok(Store {
			inner: Arc::new(Inner {
				dir,
				state: RwLock::new(state),
				snapshots: RwLock::new(BTreeMap::new()),
				wal: Mutex::new(Wal { file, len }),
				live_bytes: AtomicIsize::new(live_bytes as isize),
				sync_on_commit: options.sync_on_commit,
			}),
		})
	}

	pub fn dir(&self) -> &Path {
		&self.inner.dir
	}

	/// Approximate bytes of live keys and values. Exposed so a test can check the incrementally
	/// maintained counter against a fresh walk of the state.
	pub fn live_bytes(&self) -> usize {
		self.inner.live_bytes.load(Ordering::Relaxed).max(0) as usize
	}

	/// The latest committed version.
	pub fn version(&self) -> u64 {
		self.inner.state.read().version
	}

	/// How many snapshot versions are registered, i.e. how many distinct read views are live.
	pub fn live_snapshot_versions(&self) -> usize {
		self.inner.snapshots.read().len()
	}

	pub fn live_key_count(&self) -> usize {
		let state = self.inner.state.read();
		let version = state.version;
		state
			.data
			.keys()
			.filter(|key| state.get(key, version).is_some())
			.count()
	}

	/// Pin a read view at the latest committed version.
	///
	/// The version is registered while the state read guard is still held. Releasing it first would
	/// open a gap: a commit landing in that gap would compute its collection horizon without this
	/// snapshot registered, and would prune history the snapshot has not read yet. Lock order is
	/// state then snapshots, which is the same order a commit takes (state for writing, then
	/// snapshots to read the horizon), so the two cannot deadlock.
	pub fn snapshot(&self) -> Snapshot {
		let version = {
			let state = self.inner.state.read();
			let version = state.version;
			*self.inner.snapshots.write().entry(version).or_insert(0) += 1;
			version
		};

		Snapshot {
			store: self.clone(),
			version,
		}
	}

	/// The value of `key` at `version`.
	pub fn get(&self, key: &[u8], version: u64) -> Option<Vec<u8>> {
		self.inner.state.read().get(key, version).map(<[u8]>::to_vec)
	}

	/// The value of `key` at the latest committed version.
	pub fn get_latest(&self, key: &[u8]) -> Option<Vec<u8>> {
		let state = self.inner.state.read();
		let version = state.version;
		state.get(key, version).map(<[u8]>::to_vec)
	}

	/// One fetch of `[begin, end)` at `version`, stopping on the row limit or the byte budget.
	///
	/// This is the whole range-read contract in one place: the row limit and the byte budget both
	/// count rows the caller receives, and an empty fetch always has room for one more row, so an
	/// oversized value cannot stall a chunked scan on itself.
	pub fn scan(
		&self,
		begin: &[u8],
		end: &[u8],
		version: u64,
		reverse: bool,
		limit: Option<usize>,
		target_bytes: usize,
	) -> ScanResult {
		let state = self.inner.state.read();

		let mut rows: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
		let limit = limit.unwrap_or(usize::MAX);
		let mut bytes = 0usize;
		let mut more = false;

		// When reversing, walk descending from the end so `limit` selects the highest keys in range,
		// which is what FoundationDB does. Limiting a forward scan and reversing afterwards would
		// return the lowest keys instead.
		if reverse {
			let range: std::iter::Rev<btree_map::Range<'_, Vec<u8>, Chain>> = state
				.data
				.range::<[u8], _>((Bound::Excluded(begin), Bound::Unbounded))
				.rev();
			for (key, chain) in range {
				if key.as_slice() >= end {
					continue;
				}
				let Some(value) = State::live(chain, version) else {
					continue;
				};

				if budget_spent(&rows, limit, bytes, target_bytes) {
					more = true;
					break;
				}

				bytes += key.len() + value.len();
				rows.push((key.clone(), value.to_vec()));
			}
		} else {
			let range: btree_map::Range<'_, Vec<u8>, Chain> = state
				.data
				.range::<[u8], _>((Bound::Included(begin), Bound::Excluded(end)));
			for (key, chain) in range {
				let Some(value) = State::live(chain, version) else {
					continue;
				};

				if budget_spent(&rows, limit, bytes, target_bytes) {
					more = true;
					break;
				}

				bytes += key.len() + value.len();
				rows.push((key.clone(), value.to_vec()));
			}
		}

		let last_key = rows.last().map(|(key, _)| key.clone());
		ScanResult {
			rows,
			more,
			last_key,
		}
	}

	/// Key selector resolutions, the four FoundationDB forms.
	pub fn first_greater_or_equal(&self, key: &[u8], version: u64) -> Option<Vec<u8>> {
		let state = self.inner.state.read();
		state
			.data
			.range::<[u8], _>((Bound::Included(key), Bound::Unbounded))
			.find_map(|(k, chain)| State::live(chain, version).map(|_| k.clone()))
	}

	pub fn first_greater_than(&self, key: &[u8], version: u64) -> Option<Vec<u8>> {
		let state = self.inner.state.read();
		state
			.data
			.range::<[u8], _>((Bound::Included(key), Bound::Unbounded))
			.find(|(k, chain)| k.as_slice() > key && State::live(chain, version).is_some())
			.map(|(k, _)| k.clone())
	}

	pub fn last_less_than(&self, key: &[u8], version: u64) -> Option<Vec<u8>> {
		let state = self.inner.state.read();
		state
			.data
			.range::<[u8], _>((Bound::Unbounded, Bound::Excluded(key)))
			.rev()
			.find(|(_, chain)| State::live(chain, version).is_some())
			.map(|(k, _)| k.clone())
	}

	pub fn last_less_or_equal(&self, key: &[u8], version: u64) -> Option<Vec<u8>> {
		let state = self.inner.state.read();
		state
			.data
			.range::<[u8], _>((Bound::Unbounded, Bound::Included(key)))
			.rev()
			.find(|(_, chain)| State::live(chain, version).is_some())
			.map(|(k, _)| k.clone())
	}

	/// Sum of key plus value bytes over the live keys in `[begin, end)` at the latest version.
	pub fn estimated_range_size(&self, begin: &[u8], end: &[u8]) -> i64 {
		let state = self.inner.state.read();
		let version = state.version;

		state
			.data
			.range::<[u8], _>((Bound::Included(begin), Bound::Excluded(end)))
			.map(|(key, chain)| match State::live(chain, version) {
				Some(value) => (key.len() + value.len()) as i64,
				None => 0,
			})
			.sum()
	}

	/// Run `f` against a write view and commit everything it did as one atomic batch at the next
	/// version.
	///
	/// The batch's mutations reach the WAL before the version is published, and an error at any point
	/// leaves the state exactly as it was, so a commit is all-or-nothing.
	pub fn commit<T>(&self, f: impl FnOnce(&mut CommitView) -> Result<T>) -> Result<T> {
		let mut state = self.inner.state.write();
		let version = state.version + 1;

		let (value, mutations) = {
			let mut view = CommitView {
				state: &state,
				version,
				batch: BTreeMap::new(),
			};
			let value = f(&mut view)?;
			let mutations = view.take_mutations();
			(value, mutations)
		};

		self.finish_commit(&mut state, version, mutations)?;

		Ok(value)
	}

	/// Resolve a batch against the latest committed state without committing it, so the resolved
	/// mutations can be applied later by [`Store::apply_mutations`].
	///
	/// This is what a driver needs when the commit path has an async step in the middle: a conflict
	/// check that has to await cannot hold the write lock the resolution is pinned under.
	pub fn preview<T>(&self, f: impl FnOnce(&mut CommitView) -> Result<T>) -> Result<T> {
		let state = self.inner.state.read();
		let version = state.version + 1;

		let mut view = CommitView {
			state: &state,
			version,
			batch: BTreeMap::new(),
		};

		f(&mut view)
	}

	/// Apply mutations that were already resolved by [`Store::preview`], atomically at the next
	/// version.
	pub fn apply_mutations(&self, mutations: Vec<Mutation>) -> Result<()> {
		let mut state = self.inner.state.write();
		let version = state.version + 1;

		self.finish_commit(&mut state, version, mutations)
	}

	/// Apply, log, publish and collect, in that order, under an already-held write lock.
	fn finish_commit(
		&self,
		state: &mut RwLockWriteGuard<'_, State>,
		version: u64,
		mutations: Vec<Mutation>,
	) -> Result<()> {
		let undo = self.inner.apply(state, version, &mutations);
		if let Err(error) = self.inner.append_wal(version, &mutations) {
			self.inner.undo(state, &undo);
			return Err(error);
		}
		state.version = version;

		// Every version an older snapshot can still reach. Nothing below it can be read again, so it
		// is only keeping the chains alive.
		let horizon = self
			.inner
			.snapshots
			.read()
			.keys()
			.next()
			.copied()
			.unwrap_or(version)
			.min(version);
		gc(state, &mutations, horizon);

		if self.wal_needs_compaction() {
			self.compact(state)
				.context("failed to compact sangstore write-ahead log")?;
		}

		Ok(())
	}

	fn wal_needs_compaction(&self) -> bool {
		let wal_len = self.inner.wal.lock().len;
		let live = self.inner.live_bytes.load(Ordering::Relaxed).max(0) as u64;
		wal_len > MIN_COMPACTION_WAL_BYTES.max(live)
	}

	/// Write `base.sang.tmp`, rename it over `base.sang`, then truncate the WAL.
	///
	/// Held under the state write lock, so the snapshot written is consistent and no commit can land
	/// between the two. The rename is atomic, so a crash before the truncate leaves a WAL whose records
	/// are all at or below the base version, which replay skips.
	fn compact(&self, state: &mut State) -> Result<()> {
		let base = self.inner.dir.join("base.sang");
		let tmp = self.inner.dir.join("base.sang.tmp");

		let live = state.live_size();
		write_base(&tmp, state)?;

		std::fs::rename(&tmp, &base).context("failed to rename compacted base over base.sang")?;

		// The rename has to be durable before the log it replaces is thrown away, or a machine that
		// dies here could lose the rename and keep the truncate — which loses the whole database, not
		// just recent commits. Renaming is a directory operation, so it is the directory that has to
		// be synced, and that costs one fsync on a rare path, so it is done whether or not
		// `sync_on_commit` is set: this one protects all the old data, not just the newest record.
		File::open(&self.inner.dir)
			.context("failed to open the sangstore directory to sync it")?
			.sync_all()
			.context("failed to sync the sangstore directory after compaction")?;

		// Truncating an append-mode file is fine: `O_APPEND` moves the next write to the new end
		// rather than to a remembered offset, so there is no cursor left pointing into the old data.
		let mut wal = self.inner.wal.lock();
		wal.file
			.set_len(0)
			.context("failed to truncate sangstore write-ahead log after compaction")?;
		wal.len = 0;
		if self.inner.sync_on_commit {
			wal.file
				.sync_data()
				.context("failed to sync sangstore write-ahead log after compaction")?;
		}

		tracing::debug!(
			path=%self.inner.dir.display(),
			live_bytes=live,
			"compacted sangstore base"
		);

		Ok(())
	}

	/// Compact now rather than waiting for the WAL to exceed its threshold.
	///
	/// This rewrites `base.sang` and truncates the log, so it is the same operation a crash between
	/// the two would leave half done. Exposed because an operator may want the log short without
	/// waiting to write 64 MiB, and because the recovery test needs to produce that window on demand.
	pub fn compact_now(&self) -> Result<()> {
		let mut state = self.inner.state.write();
		self.compact(&mut state)
			.context("failed to compact sangstore write-ahead log")
	}

	/// How many versions of `key` the chain still holds.
	///
	/// A key rewritten once and never read again keeps only one entry, because collection drops the
	/// history no live snapshot can reach. Diagnostic, and what the collection tests assert on.
	pub fn version_history_len(&self, key: &[u8]) -> usize {
		self.inner.state.read().data.get(key).map_or(0, Vec::len)
	}

	/// Write a standalone, openable copy of the latest state into `path`.
	pub fn checkpoint(&self, path: &Path) -> Result<()> {
		std::fs::create_dir_all(path).context("failed to create checkpoint directory")?;

		let state = self.inner.state.read();
		write_base(&path.join("base.sang"), &state)?;

		// The copy has no history to replay, so its log is empty rather than a copy of ours.
		File::create(path.join("wal.log")).context("failed to create checkpoint write-ahead log")?;

		Ok(())
	}
}

/// Whether this fetch has taken everything it is allowed to.
fn budget_spent(
	rows: &[(Vec<u8>, Vec<u8>)],
	limit: usize,
	bytes: usize,
	target_bytes: usize,
) -> bool {
	if rows.len() >= limit {
		return true;
	}

	// An empty fetch always has budget for one more row. A value larger than the whole byte budget
	// would otherwise come back as an empty chunk, leaving the scan unable to advance past it.
	!rows.is_empty() && target_bytes != 0 && bytes >= target_bytes
}

/// Drop history no live snapshot can still reach, for the chains this commit touched.
///
/// `horizon` is the oldest version any live snapshot could read at. Everything before the newest
/// entry at or below it is unreachable, because the chain is ascending and a reader at `horizon`
/// takes the newest such entry.
fn gc(state: &mut State, mutations: &[Mutation], horizon: u64) {
	let mut touched: Vec<Vec<u8>> = Vec::with_capacity(mutations.len());
	for mutation in mutations {
		let key = match mutation {
			Mutation::Put { key, .. } | Mutation::Delete { key } => key,
		};
		if !touched.contains(key) {
			touched.push(key.clone());
		}
	}

	for key in touched {
		let Some(chain) = state.data.get_mut(&key) else {
			continue;
		};

		// The index one past the newest entry at or below the horizon; everything before it is dead.
		let keep_from = match chain.binary_search_by(|(v, _)| (*v).cmp(&horizon)) {
			Ok(index) => index,
			Err(0) => continue,
			Err(index) => index - 1,
		};
		if keep_from > 0 {
			chain.drain(..keep_from);
		}

		// A key whose only remaining entry is a tombstone nobody can still read is just garbage.
		if chain.len() == 1 && chain[0].0 <= horizon && chain[0].1.is_none() {
			state.data.remove(&key);
		}
	}
}

fn acquire_lock(dir: &Path) -> Result<()> {
	let path = dir.join("LOCK");

	for attempt in 0..2 {
		match OpenOptions::new()
			.write(true)
			.create_new(true)
			.open(&path)
		{
			Ok(mut file) => {
				use std::io::Write as _;
				file.write_all(LOCK_MAGIC)
					.context("failed to write sangstore lock file")?;
				file.write_all(std::process::id().to_string().as_bytes())
					.context("failed to write sangstore lock file")?;
				return Ok(());
			}
			Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
				if attempt > 0 || !lock_is_stale(&path) {
					bail!(
						"the sangstore directory {} is locked by another process; \
						 remove {} if that process is gone",
						dir.display(),
						path.display()
					);
				}
				std::fs::remove_file(&path)
					.context("failed to remove a stale sangstore lock file")?;
			}
			Err(error) => {
				return Err(error).context("failed to create sangstore lock file");
			}
		}
	}

	bail!("failed to acquire the sangstore directory lock")
}

/// Whether the lock file names a process that is no longer running.
fn lock_is_stale(path: &Path) -> bool {
	let Ok(contents) = std::fs::read(path) else {
		return false;
	};
	if contents.len() <= LOCK_MAGIC.len() || &contents[..LOCK_MAGIC.len()] != LOCK_MAGIC {
		return false;
	}
	let Some(pid) = std::str::from_utf8(&contents[LOCK_MAGIC.len()..])
		.ok()
		.and_then(|pid| pid.trim().parse::<u32>().ok())
	else {
		return false;
	};

	// `/proc` is the only liveness check that does not require signalling the other process.
	if !Path::new("/proc").exists() {
		return false;
	}
	!Path::new(&format!("/proc/{pid}")).exists()
}

fn write_base(path: &Path, state: &State) -> Result<()> {
	// The entry count has to be the number of *live* entries, not the number of chains: a chain whose
	// newest entry at this version is a tombstone is not in the snapshot. Collect first, then write,
	// so the header count matches the body exactly.
	let live: Vec<(&Vec<u8>, &[u8])> = state
		.data
		.iter()
		.filter_map(|(key, chain)| State::live(chain, state.version).map(|value| (key, value)))
		.collect();

	let mut buffer = Vec::new();
	buffer.extend_from_slice(BASE_MAGIC);
	buffer.extend_from_slice(&state.version.to_le_bytes());
	buffer.extend_from_slice(&(live.len() as u64).to_le_bytes());

	for (key, value) in live {
		buffer.extend_from_slice(&(key.len() as u32).to_le_bytes());
		buffer.extend_from_slice(key);
		buffer.extend_from_slice(&(value.len() as u32).to_le_bytes());
		buffer.extend_from_slice(value);
	}

	buffer.extend_from_slice(&crc32(&buffer).to_le_bytes());

	let mut file = File::create(path).context("failed to create sangstore base file")?;
	file.write_all(&buffer)
		.context("failed to write sangstore base file")?;
	file.sync_data()
		.context("failed to sync sangstore base file")?;

	Ok(())
}

fn load_base(dir: &Path) -> Result<Option<State>> {
	let path = dir.join("base.sang");
	let Ok(bytes) = std::fs::read(&path) else {
		return Ok(None);
	};

	if bytes.len() < 16 + 8 + 4 || &bytes[..8] != BASE_MAGIC {
		bail!("{} is not a sangstore base file", path.display());
	}

	let body_len = bytes.len() - 4;
	let expected = u32::from_le_bytes(bytes[body_len..].try_into().expect("4 bytes"));
	if crc32(&bytes[..body_len]) != expected {
		bail!("{} failed its checksum", path.display());
	}

	let version = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
	let declared = u64::from_le_bytes(bytes[16..24].try_into().expect("8 bytes"));

	let mut data = BTreeMap::new();
	let mut cursor = 24;
	for _ in 0..declared {
		let Some(key_len) = read_u32(&bytes, &mut cursor) else {
			break;
		};
		let Some(key) = read_bytes(&bytes, &mut cursor, key_len as usize) else {
			break;
		};
		let Some(value_len) = read_u32(&bytes, &mut cursor) else {
			break;
		};
		let Some(value) = read_bytes(&bytes, &mut cursor, value_len as usize) else {
			break;
		};

		data.insert(key, vec![(version, Some(Arc::from(value.as_slice())))]);
	}

	Ok(Some(State { data, version }))
}

/// Replay `wal.log` into `state`, truncating at the first record that is torn or fails its checksum.
///
/// Records at or below the state's version were already folded into a base file, so they are skipped
/// rather than reapplied.
fn replay_wal(dir: &Path, state: &mut State) -> Result<()> {
	let path = dir.join("wal.log");
	let Ok(bytes) = std::fs::read(&path) else {
		return Ok(());
	};

	let mut cursor = 0usize;
	while cursor + 8 <= bytes.len() {
		let payload_len =
			u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().expect("4 bytes")) as usize;
		let expected = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().expect("4 bytes"));
		let body_start = cursor + 8;
		let Some(body_end) = body_start.checked_add(payload_len).filter(|end| *end <= bytes.len())
		else {
			// The record claims more than the file holds: a torn tail.
			break;
		};

		if crc32(&bytes[body_start..body_end]) != expected {
			break;
		}

		let mut inner = body_start;
		let version = match read_u64(&bytes, &mut inner) {
			Some(version) => version,
			None => break,
		};
		let Some(count) = read_u32(&bytes, &mut inner) else {
			break;
		};

		let mut mutations = Vec::with_capacity(count as usize);
		let mut torn = false;
		for _ in 0..count {
			let Some(&tag) = bytes.get(inner) else {
				torn = true;
				break;
			};
			inner += 1;

			let Some(key_len) = read_u32(&bytes, &mut inner) else {
				torn = true;
				break;
			};
			let Some(key) = read_bytes(&bytes, &mut inner, key_len as usize) else {
				torn = true;
				break;
			};

			match tag {
				TAG_PUT => {
					let Some(value_len) = read_u32(&bytes, &mut inner) else {
						torn = true;
						break;
					};
					let Some(value) = read_bytes(&bytes, &mut inner, value_len as usize) else {
						torn = true;
						break;
					};
					mutations.push(Mutation::Put {
						key,
						value: Arc::from(value.as_slice()),
					});
				}
				TAG_DELETE => mutations.push(Mutation::Delete { key }),
				_ => {
					torn = true;
					break;
				}
			}
		}

		if torn {
			break;
		}

		if version > state.version {
			apply_replay(state, version, &mutations);
			state.version = version;
		}

		cursor = body_end;
	}

	if cursor < bytes.len() {
		let file = OpenOptions::new()
			.write(true)
			.open(&path)
			.context("failed to open sangstore write-ahead log to truncate a torn tail")?;
		file.set_len(cursor as u64)
			.context("failed to truncate a torn sangstore write-ahead tail")?;
		tracing::warn!(
			path=%path.display(),
			kept=cursor,
			dropped=bytes.len() - cursor,
			"truncated a torn write-ahead tail on open"
		);
	}

	Ok(())
}

/// Apply replayed mutations with the same undo-free path a live commit uses, minus the accounting:
/// `live_bytes` is recomputed from the finished state instead.
fn apply_replay(state: &mut State, version: u64, mutations: &[Mutation]) {
	for mutation in mutations {
		match mutation {
			Mutation::Put { key, value } => {
				state
					.data
					.entry(key.clone())
					.or_default()
					.push((version, Some(value.clone())));
			}
			Mutation::Delete { key } => {
				state.data.entry(key.clone()).or_default().push((version, None));
			}
		}
	}
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Option<u32> {
	let slice = bytes.get(*cursor..*cursor + 4)?;
	*cursor += 4;
	Some(u32::from_le_bytes(slice.try_into().expect("4 bytes")))
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Option<u64> {
	let slice = bytes.get(*cursor..*cursor + 8)?;
	*cursor += 8;
	Some(u64::from_le_bytes(slice.try_into().expect("8 bytes")))
}

fn read_bytes(bytes: &[u8], cursor: &mut usize, len: usize) -> Option<Vec<u8>> {
	let slice = bytes.get(*cursor..*cursor + len)?;
	*cursor += len;
	Some(slice.to_vec())
}

/// CRC-32 (IEEE 802.3, reflected, polynomial `0xEDB88320`).
///
/// Implemented here rather than pulled in, so the store adds no dependency for four lines of
/// arithmetic. The table is built once.
pub fn crc32(data: &[u8]) -> u32 {
	static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
	let table = TABLE.get_or_init(|| {
		let mut table = [0u32; 256];
		for (index, entry) in table.iter_mut().enumerate() {
			let mut value = index as u32;
			for _ in 0..8 {
				let mask = (value & 1).wrapping_neg();
				value = (value >> 1) ^ (0xEDB8_8320 & mask);
			}
			*entry = value;
		}
		table
	});

	let mut crc = 0xFFFF_FFFFu32;
	for &byte in data {
		crc = table[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
	}
	!crc
}

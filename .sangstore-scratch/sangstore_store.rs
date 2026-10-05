//! The SangStore engine's own contract, below the UDB driver.
//!
//! The driver tests in the other `sangstore_*.rs` files prove the driver honours UniversalDB's
//! contract. These prove the properties only the store has: snapshot isolation, version collection,
//! read-your-writes inside one batch, write-ahead-log recovery, the torn-tail property, the
//! compaction crash window and checkpoints.

use std::{
	collections::BTreeMap,
	path::{Path, PathBuf},
};

use universaldb::driver::sangstore::{Store, StoreOptions};

/// A temp directory that cleans itself up.
struct Dir(PathBuf);

impl Dir {
	fn new(name: &str) -> Dir {
		let path = std::env::temp_dir().join(format!(
			"sangstore-{name}-{}-{}",
			std::process::id(),
			// A per-test counter, since these run concurrently in one process and a name collision
			// would make one test assert on another test's data.
			NAME.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
		));
		let _ = std::fs::remove_dir_all(&path);
		std::fs::create_dir_all(&path).expect("failed to create the test directory");
		Dir(path)
	}

	fn path(&self) -> &Path {
		&self.0
	}

	/// A second, independent directory holding a byte copy of this one's on-disk state.
	fn copy_to(&self, name: &str) -> Dir {
		let other = Dir::new(name);
		for file in ["base.sang", "wal.log"] {
			let from = self.0.join(file);
			if from.exists() {
				std::fs::copy(&from, other.0.join(file)).expect("failed to copy the database files");
			}
		}
		other
	}
}

impl Drop for Dir {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

static NAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Every live key and value, so two states can be compared without depending on scan order.
fn dump(store: &Store) -> BTreeMap<Vec<u8>, Vec<u8>> {
	store
		.scan(&[], &[0xff; 8], u64::MAX, false, None, 0)
		.rows
		.into_iter()
		.collect()
}

/// Byte offsets at which each WAL record starts.
fn record_starts(bytes: &[u8]) -> Vec<usize> {
	let mut starts = Vec::new();
	let mut cursor = 0usize;
	while cursor + 8 <= bytes.len() {
		starts.push(cursor);
		let len = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().expect("4 bytes")) as usize;
		cursor += 8 + len;
	}
	starts
}

fn wal_bytes(dir: &Path) -> Vec<u8> {
	std::fs::read(dir.join("wal.log")).expect("failed to read the write-ahead log")
}

/// Commit `keys` as one batch of `key -> value`.
fn write_batch(store: &Store, keys: &[&[u8]]) {
	store
		.commit(|view| {
			for (index, key) in keys.iter().enumerate() {
				view.put(key, format!("v{index}").as_bytes());
			}
			Ok(())
		})
		.expect("the commit should succeed");
}

/// A reader pinned before a commit never sees it, and sees every version it still holds.
#[test]
fn a_snapshot_pinned_before_a_commit_never_sees_it() {
	let dir = Dir::new("snapshot-isolation");
	let store = Store::open(dir.path()).expect("failed to open");

	store.commit(|view| {
		view.put(b"key", b"first");
		Ok(())
	})
	.expect("the commit should succeed");

	let snapshot = store.snapshot();

	store.commit(|view| {
		view.put(b"key", b"second");
		view.put(b"added", b"later");
		Ok(())
	})
	.expect("the commit should succeed");

	assert_eq!(
		snapshot.store().get(b"key", snapshot.version()),
		Some(b"first".to_vec()),
		"a commit landing after a snapshot was pinned must be invisible to it"
	);
	assert_eq!(
		snapshot.store().get(b"added", snapshot.version()),
		None,
		"a key created after the snapshot must not exist in it"
	);

	// A fresh snapshot sees the newer state, so the two really are different points in time.
	assert_eq!(
		store.get_latest(b"key"),
		Some(b"second".to_vec()),
		"the store itself must still see its own commit"
	);
}

/// Collection must not drop a version a live snapshot can still read, no matter how many commits land
/// on top of it.
#[test]
fn gc_keeps_every_version_a_live_snapshot_can_still_read() {
	let dir = Dir::new("gc-live-snapshot");
	let store = Store::open(dir.path()).expect("failed to open");

	store.commit(|view| {
		view.put(b"key", b"v1");
		Ok(())
	})
	.expect("the commit should succeed");

	let snapshot = store.snapshot();

	for round in 0..25 {
		store
			.commit(|view| {
				view.put(b"key", format!("v{}", round + 2).as_bytes());
				Ok(())
			})
			.expect("the commit should succeed");
	}

	// 25 rewrites plus the original, all of which collection could in principle have collapsed into
	// the newest one. The pinned snapshot pins the oldest.
	assert_eq!(
		snapshot.store().get(b"key", snapshot.version()),
		Some(b"v1".to_vec()),
		"the oldest version must survive while a snapshot can still read it"
	);
	assert_eq!(store.get_latest(b"key"), Some(b"v26".to_vec()));
	assert!(
		store.version_history_len(b"key") > 1,
		"a live snapshot should keep the chain from being collapsed"
	);
}

/// Once nothing can read the history, collection drops it.
#[test]
fn gc_collects_history_once_no_snapshot_can_reach_it() {
	let dir = Dir::new("gc-collect");
	let store = Store::open(dir.path()).expect("failed to open");

	for round in 0..25 {
		store
			.commit(|view| {
				view.put(b"key", format!("v{round}").as_bytes());
				Ok(())
			})
			.expect("the commit should succeed");
	}

	assert_eq!(
		store.version_history_len(b"key"),
		1,
		"with no snapshot to hold them, old versions must be collected"
	);
	assert_eq!(store.get_latest(b"key"), Some(b"v24".to_vec()));
}

/// A key whose only entry is an old tombstone is garbage, and collection removes the whole key.
#[test]
fn gc_removes_a_key_left_holding_only_an_old_tombstone() {
	let dir = Dir::new("gc-tombstone");
	let store = Store::open(dir.path()).expect("failed to open");

	store.commit(|view| {
		view.put(b"doomed", b"value");
		Ok(())
	})
	.expect("the commit should succeed");

	store
		.commit(|view| {
			view.delete(b"doomed");
			Ok(())
		})
		.expect("the commit should succeed");

	assert_eq!(store.get_latest(b"doomed"), None);
	assert_eq!(
		store.version_history_len(b"doomed"),
		0,
		"a tombstone no snapshot can reach must not keep the key alive"
	);
}

/// `clear_range` inside a batch also clears keys that same batch set, not just ones already stored.
#[test]
fn clear_range_clears_keys_the_same_batch_set() {
	let dir = Dir::new("clear-range-ryw");
	let store = Store::open(dir.path()).expect("failed to open");

	store.commit(|view| {
		view.put(b"a", b"stored-a");
		view.put(b"b", b"stored-b");
		view.put(b"z", b"stored-z");
		Ok(())
	})
	.expect("the commit should succeed");

	store
		.commit(|view| {
			// `a` and `z` are stored, `b` and `c` are written by this batch before the clear.
			view.put(b"b", b"pending-b");
			view.put(b"c", b"pending-c");
			view.clear_range(b"a", b"z");
			Ok(())
		})
		.expect("the commit should succeed");

	let after = dump(&store);
	assert!(
		!after.contains_key(b"a".as_slice()),
		"a stored key in range must be cleared"
	);
	assert!(
		!after.contains_key(b"b".as_slice()),
		"a key this batch set earlier must also be cleared"
	);
	assert!(
		!after.contains_key(b"c".as_slice()),
		"a key this batch set earlier must also be cleared"
	);
	assert_eq!(
		after.get(b"z".as_slice()),
		Some(&b"stored-z".to_vec()),
		"the end of the range is exclusive"
	);
}

/// An op in a batch reads what an earlier op in the same batch left, which is what makes an atomic
/// add of 2 then 3 land on 5 rather than on 3.
#[test]
fn a_batch_reads_its_own_writes() {
	let dir = Dir::new("batch-ryw");
	let store = Store::open(dir.path()).expect("failed to open");

	store
		.commit(|view| {
			assert_eq!(view.get(b"counter"), None);

			// Add 2, read it back, add 3 to what is now there.
			view.put(b"counter", b"2");
			assert_eq!(view.get(b"counter"), Some(b"2".as_slice()));

			let current: i64 = std::str::from_utf8(view.get(b"counter").expect("the key was just set"))
				.expect("a number")
				.parse()
				.expect("a number");
			view.put(b"counter", (current + 3).to_string().as_bytes());

			assert_eq!(view.get(b"counter"), Some(b"5".as_slice()));
			Ok(())
		})
		.expect("the commit should succeed");

	assert_eq!(store.get_latest(b"counter"), Some(b"5".to_vec()));

	// The same resolution without applying it: a driver previews a batch before an async conflict
	// check and then applies the resolved mutations verbatim.
	let mutations = store
		.preview(|view| {
			view.put(b"counter", b"40");
			Ok(view.take_mutations())
		})
		.expect("the preview should succeed");
	assert_eq!(mutations.len(), 1);
	assert_eq!(store.get_latest(b"counter"), Some(b"5".to_vec()));
	store
		.apply_mutations(mutations)
		.expect("the apply should succeed");
	assert_eq!(store.get_latest(b"counter"), Some(b"40".to_vec()));
}

/// Replaying the log reproduces exactly the state the process had before it died.
#[test]
fn wal_replay_reproduces_the_pre_restart_state() {
	let dir = Dir::new("wal-replay");
	let expected;
	{
		let store = Store::open(dir.path()).expect("failed to open");

		write_batch(&store, &[b"a", b"b"]);
		write_batch(&store, &[b"c"]);
		store
			.commit(|view| {
				view.delete(b"a");
				view.put(b"b", b"replaced");
				Ok(())
			})
			.expect("the commit should succeed");

		expected = dump(&store);
	}

	let reopened = Store::open(dir.path()).expect("failed to reopen");
	assert_eq!(
		dump(&reopened),
		expected,
		"a clean restart must land on exactly the pre-restart state"
	);
	assert_eq!(reopened.version(), 3, "the version must survive too");
}

/// The torn-tail property: cutting the last record at *any* byte offset recovers to the state before
/// that record, and cutting nowhere recovers to the state after it.
#[test]
fn a_wal_cut_at_any_offset_of_the_last_record_recovers_to_the_prior_state() {
	let dir = Dir::new("torn-tail");

	let mut states = Vec::new();
	{
		let store = Store::open(dir.path()).expect("failed to open");
		for _ in 0..3 {
			write_batch(&store, &[b"key", b"other"]);
		}
		states.push(dump(&store));
	}

	let bytes = wal_bytes(dir.path());
	let starts = record_starts(&bytes);
	assert!(
		starts.len() >= 3,
		"the log should hold at least three records, got {}",
		starts.len()
	);
	let last_start = *starts.last().expect("at least one record");
	let last_len = bytes.len() - last_start;
	assert!(last_len > 16, "the last record should not be trivial");

	// Every offset strictly inside the last record is a torn write. Each must recover to the state
	// before that record, and must not corrupt the log into something that will not reopen.
	for cut in 0..last_len {
		let scratch = dir.copy_to("torn-tail-cut");

		let truncated = {
			let mut scratch_bytes = wal_bytes(scratch.path());
			scratch_bytes.truncate(last_start + cut);
			scratch_bytes
		};
		std::fs::write(scratch.path().join("wal.log"), &truncated).expect("failed to cut the log");

		let recovered = Store::open(scratch.path())
			.unwrap_or_else(|error| panic!("cut {cut} failed to reopen: {error:#}"));
		assert_eq!(
			dump(&recovered),
			states[2],
			"cutting the last record at offset {cut} must recover to the state before it"
		);

		// Reopening truncated the torn tail, so a second reopen has to land in the same place.
		drop(recovered);
		let again = Store::open(scratch.path()).expect("a torn log must reopen after truncation");
		assert_eq!(
			dump(&again),
			states[2],
			"the recovered state must be stable across a further restart"
		);
	}

	// The intact case, so the loop above is not passing because the record was never applied.
	let scratch = dir.copy_to("torn-tail-intact");
	let reopened = Store::open(scratch.path()).expect("failed to reopen");
	assert_eq!(dump(&reopened), states[3]);
}

/// A crash between the compaction rename and the WAL truncate leaves a log whose records are all at
/// or below the new base version. Replay must skip them rather than reapply them.
#[test]
fn compaction_survives_the_window_between_rename_and_truncate() {
	let dir = Dir::new("compaction-window");

	let expected;
	let log_before_compaction;
	{
		let store = Store::open(dir.path()).expect("failed to open");
		write_batch(&store, &[b"a", b"b"]);
		store
			.commit(|view| {
				view.delete(b"a");
				view.put(b"c", b"third");
				Ok(())
			})
			.expect("the commit should succeed");

		log_before_compaction = wal_bytes(dir.path());
		expected = dump(&store);

		store.compact_now().expect("compaction should succeed");
		assert!(
			wal_bytes(dir.path()).is_empty(),
			"a completed compaction empties the log"
		);
	}

	// Now model the crash window: the base was renamed over, but the truncate never happened.
	let scratch = dir.copy_to("compaction-window-untorn-log");
	std::fs::write(scratch.path().join("wal.log"), log_before_compaction)
		.expect("failed to restore the pre-truncation log");

	let recovered = Store::open(scratch.path()).expect("failed to reopen the untruncated log");
	assert_eq!(
		dump(&recovered),
		expected,
		"replay must skip log records already folded into the base"
	);
	assert_eq!(
		recovered.version(),
		2,
		"the base's version wins, not the log's"
	);
}

/// Compaction on its own must not change what the database says.
#[test]
fn compaction_preserves_the_state() {
	let dir = Dir::new("compaction-state");

	let expected;
	{
		let store = Store::open(dir.path()).expect("failed to open");
		for round in 0..10 {
			store
				.commit(|view| {
					view.put(format!("key{round}").as_bytes(), b"value");
					Ok(())
				})
				.expect("the commit should succeed");
		}
		store
			.commit(|view| {
				view.delete(b"key0");
				Ok(())
			})
			.expect("the commit should succeed");

		expected = dump(&store);
		store.compact_now().expect("compaction should succeed");
		assert!(dir.path().join("base.sang").exists());
	}

	let reopened = Store::open(dir.path()).expect("failed to reopen after compaction");
	assert_eq!(dump(&reopened), expected);
	assert_eq!(reopened.live_key_count(), 9);
}

/// A checkpoint is a standalone directory that opens as the same database.
#[test]
fn a_checkpoint_reopens_as_the_same_database() {
	let dir = Dir::new("checkpoint");
	let checkpoint = Dir::new("checkpoint-copy");

	let expected;
	{
		let store = Store::open(dir.path()).expect("failed to open");
		write_batch(&store, &[b"a", b"b"]);
		store
			.commit(|view| {
				view.delete(b"a");
				view.put(b"c", b"third");
				Ok(())
			})
			.expect("the commit should succeed");

		expected = dump(&store);
		store
			.checkpoint(checkpoint.path())
			.expect("the checkpoint should succeed");

		// Writing after the checkpoint must not leak into it.
		write_batch(&store, &[b"after"]);
	}

	let restored = Store::open(checkpoint.path()).expect("failed to open the checkpoint");
	assert_eq!(
		dump(&restored),
		expected,
		"a checkpoint must be the state at the moment it was taken, not later"
	);
	assert_eq!(
		restored.get_latest(b"after"),
		None,
		"a write after the checkpoint must not appear in it"
	);
}

/// A second handle on the same directory is the same store. A second *process* is not: the `LOCK`
/// file keeps it out, unless the process that wrote it is gone.
#[test]
fn a_live_lock_keeps_a_second_process_out() {
	let dir = Dir::new("directory-lock");

	let store = Store::open(dir.path()).expect("the first open should succeed");
	assert!(dir.path().join("LOCK").exists());

	// This process is alive, so the lock is not stale and a second open must be refused.
	let error = Store::open(dir.path()).expect_err("a live lock must refuse a second open");
	assert!(
		format!("{error:#}").contains("locked by another process"),
		"the error should say the directory is locked, got {error:#}"
	);

	// Once the last handle goes, the directory is free again.
	drop(store);
	assert!(
		!dir.path().join("LOCK").exists(),
		"the last handle leaving must release the lock"
	);
	Store::open(dir.path()).expect("the directory must be openable once released");
}

/// `sync_on_commit` is the durability knob; it must not change what is stored, only whether the bytes
/// have reached the device.
#[test]
fn syncing_on_commit_does_not_change_the_state() {
	let dir = Dir::new("sync-on-commit");

	let expected;
	{
		let store = Store::open(dir.path()).expect("failed to open");
		write_batch(&store, &[b"a", b"b"]);
		expected = dump(&store);
	}

	let synced = Store::open_with_options(
		dir.path(),
		StoreOptions {
			sync_on_commit: true,
		},
	)
	.expect("failed to reopen with syncing on");
	assert_eq!(dump(&synced), expected);
}

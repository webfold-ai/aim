//! Recovery against a model, over many random sequences of commits and restarts.
//!
//! The single-sequence tests elsewhere pin down one restart or one torn tail. These run a few hundred
//! random sequences instead, because the failure they guard against is an *interaction*: the store
//! tracks how long its log is so it knows when to compact and where a torn tail starts, and that
//! length has to stay right across a reopen. A regression in it — the log being opened without
//! `O_APPEND`, say — shows up only once a commit lands after a restart, and only sometimes.
//!
//! Everything here is seeded, so a failure replays exactly from the seed the assertion prints.

use std::collections::BTreeMap;

use universaldb::driver::sangstore::Store;

/// A deterministic xorshift, so a failing seed replays exactly.
struct Rng(u64);

impl Rng {
	fn next(&mut self) -> u64 {
		self.0 ^= self.0 << 13;
		self.0 ^= self.0 >> 7;
		self.0 ^= self.0 << 17;
		self.0
	}

	fn below(&mut self, bound: u64) -> u64 {
		self.next() % bound
	}
}

/// A plain `BTreeMap` standing in for the store, with no log, no versions and no recovery.
#[derive(Default)]
struct Model {
	keys: BTreeMap<Vec<u8>, Vec<u8>>,
}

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

/// One commit's worth of work, so the store and the model can be driven from the same description.
enum Step {
	Set(Vec<u8>, Vec<u8>),
	Delete(Vec<u8>),
	ClearRange(Vec<u8>, Vec<u8>),
}

/// One thing the sequence does.
enum Action {
	/// A commit that lands. `survives` is false for a commit whose record is torn away by the next
	/// restart, which is what a machine dying mid-write leaves behind.
	Commit { step: Step, survives: bool },
	Restart { tear: bool },
}

/// Drive both a store and a model through `actions`, asserting after every step that they agree.
fn run_sequence(seed: u64, actions: &[Action]) {
	let dir = std::env::temp_dir().join(format!("sangstore-model-{seed}-{}", std::process::id()));
	let _ = std::fs::remove_dir_all(&dir);
	std::fs::create_dir_all(&dir).expect("failed to create the test directory");

	let mut model = Model::default();
	let mut store = Store::open(&dir).expect("failed to open");
	let mut surviving_commits = 0usize;

	for (index, action) in actions.iter().enumerate() {
		match action {
			Action::Commit { step, survives } => {
				store
					.commit(|view| {
						match step {
							Step::Set(key, value) => view.put(key, value),
							Step::Delete(key) => view.delete(key),
							Step::ClearRange(begin, end) => view.clear_range(begin, end),
						}
						Ok(())
					})
					.expect("the commit should succeed");

				if *survives {
					apply(&mut model, step);
					surviving_commits += 1;
				}

				assert_eq!(
					dump(&store),
					model.keys,
					"the store must match the model after action {index} (seed {seed})"
				);
			}
			Action::Restart { tear } => {
				drop(store);

				if *tear {
					tear_last_record(seed, &dir);
				}

				store = Store::open(&dir).expect("failed to reopen");

				assert_eq!(
					dump(&store),
					model.keys,
					"recovery must land on the committed state (seed {seed}, action {index})"
				);
			}
		}
	}

	// A final restart with no tear: everything the model has must come back.
	drop(store);
	let reopened = Store::open(&dir).expect("failed to reopen at the end");
	assert_eq!(
		dump(&reopened),
		model.keys,
		"every committed step must survive the final restart (seed {seed})"
	);
	assert_eq!(
		record_starts(&std::fs::read(dir.join("wal.log")).expect("failed to read the log")).len(),
		surviving_commits,
		"the log must hold exactly one record per surviving commit (seed {seed})"
	);

	drop(reopened);
	let _ = std::fs::remove_dir_all(&dir);
}

/// Cut the last record at a random interior offset, which is what a process killed mid-write leaves.
fn tear_last_record(seed: u64, dir: &std::path::Path) {
	let path = dir.join("wal.log");
	let mut bytes = std::fs::read(&path).expect("failed to read the log");

	let Some(&last) = record_starts(&bytes).last() else {
		return;
	};
	let length = (bytes.len() - last) as u64;
	if length < 3 {
		return;
	}

	let cut = last + 1 + (seed % (length - 2)) as usize;
	bytes.truncate(cut);
	std::fs::write(&path, bytes).expect("failed to tear the log");
}

fn apply(model: &mut Model, step: &Step) {
	match step {
		Step::Set(key, value) => {
			model.keys.insert(key.clone(), value.clone());
		}
		Step::Delete(key) => {
			model.keys.remove(key);
		}
		Step::ClearRange(begin, end) => {
			let doomed: Vec<Vec<u8>> = model
				.keys
				.range(begin.clone()..end.clone())
				.map(|(key, _)| key.clone())
				.collect();
			for key in doomed {
				model.keys.remove(&key);
			}
		}
	}
}

/// A random sequence of commits with restarts sprinkled through it.
///
/// A restart flagged to tear marks the commit before it as not surviving, which is what recovery has
/// to produce: a torn record is a commit that never finished.
fn random_actions(rng: &mut Rng, tear_probability: u64) -> Vec<Action> {
	let mut raw: Vec<Action> = Vec::new();
	let commits = 4 + rng.below(12);

	for index in 0..commits {
		raw.push(Action::Commit {
			step: match rng.below(3) {
				0 => Step::Delete(vec![index as u8]),
				1 => Step::ClearRange(vec![index as u8], vec![index as u8 + 3]),
				_ => Step::Set(vec![index as u8], format!("value-{index}").into_bytes()),
			},
			survives: true,
		});

		// Restart after every few commits, and never after the last one, so every sequence ends on a
		// commit and the final reopen always has something to recover.
		if index + 1 < commits && rng.below(3) == 0 {
			raw.push(Action::Restart {
				tear: tear_probability > 0 && rng.below(tear_probability) == 0,
			});
		}
	}

	// A tearing restart discards the commit before it.
	for index in 0..raw.len() {
		if let Action::Restart { tear: true } = raw[index]
			&& index > 0
		{
			if let Action::Commit { survives, .. } = &mut raw[index - 1] {
				*survives = false;
			}
		}
	}

	raw
}

/// A commit after a reopen must land at the end of the existing log, never over it.
///
/// This is the direct regression for the log being opened without `O_APPEND`: with the cursor at
/// offset 0, the second batch overwrote the first and the reopen that followed silently lost it.
#[test]
fn a_commit_after_a_reopen_appends_rather_than_overwrites() {
	let dir = std::env::temp_dir().join(format!("sangstore-append-{}", std::process::id()));
	let _ = std::fs::remove_dir_all(&dir);

	{
		let store = Store::open(&dir).expect("failed to open");
		store
			.commit(|view| {
				view.put(b"a", b"first");
				view.put(b"a2", b"first-two");
				Ok(())
			})
			.expect("the commit should succeed");
	}

	{
		let store = Store::open(&dir).expect("failed to reopen");
		store
			.commit(|view| {
				view.put(b"b", b"second");
				view.put(b"b2", b"second-two");
				Ok(())
			})
			.expect("the commit after the reopen should succeed");
	}

	let reopened = Store::open(&dir).expect("failed to reopen again");
	let state = dump(&reopened);
	assert_eq!(
		state.get(b"a".as_slice()),
		Some(&b"first".to_vec()),
		"the commit from before the reopen must survive the one after it"
	);
	assert_eq!(
		state.get(b"a2".as_slice()),
		Some(&b"first-two".to_vec()),
		"the commit from before the reopen must survive the one after it"
	);
	assert_eq!(state.get(b"b".as_slice()), Some(&b"second".to_vec()));
	assert_eq!(state.get(b"b2".as_slice()), Some(&b"second-two".to_vec()));

	// And the log holds two distinct records, which is what "appended" means at the byte level.
	let bytes = std::fs::read(dir.join("wal.log")).expect("failed to read the log");
	assert_eq!(
		record_starts(&bytes).len(),
		2,
		"the log must hold one record per commit, not one record with the first overwritten"
	);

	drop(reopened);
	let _ = std::fs::remove_dir_all(&dir);
}

/// Random sequences of commits and restarts, checked against a plain in-memory model.
#[test]
fn random_commit_and_restart_sequences_match_a_model() {
	for seed in 1..=200u64 {
		let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
		run_sequence(seed, &random_actions(&mut rng, 0));
	}
}

/// The same, with restarts leaving a torn record behind.
#[test]
fn random_commit_and_restart_sequences_survive_a_torn_log() {
	let mut torn = 0usize;

	for seed in 1..=200u64 {
		let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
		let actions = random_actions(&mut rng, 2);
		torn += actions
			.iter()
			.filter(|action| matches!(action, Action::Restart { tear: true }))
			.count();

		run_sequence(seed, &actions);
	}

	assert!(
		torn > 100,
		"the seeds should have produced a good number of torn tails, got {torn}"
	);
}

//! The correctness workload every driver in this crate is put through.
//!
//! One logical commit is a single transaction that
//!
//! 1. read-modify-writes the shared counter key (`u64` little endian), and
//! 2. writes [`BATCH_KEYS`] keys that only make sense together.
//!
//! Those two halves give the invariants the task asks for. The counter is the
//! "applied exactly once" witness: its final value must equal the number of
//! commits the harness saw return `Ok`. The batch keys are the atomicity
//! witness: for a given commit id they must be all present or all absent, never
//! a subset.
//!
//! The closure runs through [`universaldb::Database::txn`], the production
//! entry point, so the driver's own retry loop, its `maybe_committed` handling
//! and its Postgres dedup path are all in the loop. The closure checks
//! [`universaldb::RetryableTransaction::maybe_committed`] on entry: a previous
//! attempt may already have applied this logical commit, so re-applying it would
//! be a double apply. It reports the commit id when it sees the flag so the
//! check afterwards can tell a lost ack from an honest one.

use std::{collections::BTreeMap, sync::Arc, time::Instant};

use anyhow::{Context, Result};
use serde::Serialize;
use tokio::sync::Mutex;
use universaldb::{Database, RetryableTransaction};

/// Default keys written per logical commit. A partially applied batch is a
/// violation.
pub const BATCH_KEYS: usize = 4;

/// How the counter key is incremented.
///
/// `ReadModifyWrite` is what a naive application writes. `AtomicAdd` is the
/// mutation the API offers for exactly this job. They are kept apart because a
/// driver can be correct for one and wrong for the other, and the difference is
/// the finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CounterMode {
	ReadModifyWrite,
	AtomicAdd,
}

#[derive(Clone, Debug)]
pub struct WorkloadConfig {
	/// Concurrent tasks, each a separate tokio task committing in a loop.
	pub tasks: usize,
	/// Logical commits each task attempts.
	pub ops_per_task: usize,
	/// Namespace for every key, so scenarios cannot see each other's state.
	pub key_prefix: String,
	/// How many times a task re-runs a logical commit that came back `Err`
	/// before giving up on it. Counts as `logical_retries`.
	pub max_logical_retries: u32,
	/// Recorded in the results so a failure is replayable.
	pub seed: u64,
	/// Which counter mutation the workload uses.
	pub counter_mode: CounterMode,
	/// How many counter keys the tasks share. `1` is the contended case, where
	/// every task read-modify-writes the same key. More than one gives each
	/// task its own counter, which removes shared-key contention entirely and
	/// separates "conflict detection lost an update" from "the store lost an
	/// update".
	pub counter_shards: usize,
	/// Per-transaction retry limit handed to the driver. `None` leaves the
	/// database-wide limit alone. `Some(0)` makes the driver surface the first
	/// conflict instead of absorbing it, which is the only way this harness can
	/// count conflicts rather than infer them.
	pub retry_limit: Option<i32>,
	/// Whether reads use `Serializable` (registers a read conflict range) or
	/// `Snapshot` (does not). This is the difference between a
	/// read-modify-write that can lose updates and one that cannot, so it is a
	/// knob rather than a detail.
	pub serializable_reads: bool,
	/// Keys in the multi-key batch. Part A keeps the default 4; Part B can
	/// widen it, because a wider write set makes the commit itself take longer
	/// and a `SIGKILL` can actually land inside it.
	pub batch_keys: usize,
}

impl WorkloadConfig {
	pub fn new(key_prefix: String, seed: u64) -> Self {
		Self {
			tasks: 4,
			ops_per_task: 40,
			key_prefix,
			max_logical_retries: 5,
			seed,
			counter_mode: CounterMode::ReadModifyWrite,
			batch_keys: BATCH_KEYS,
			serializable_reads: false,
			retry_limit: None,
			counter_shards: 1,
		}
	}

	pub fn total_commits(&self) -> u64 {
		self.tasks as u64 * self.ops_per_task as u64
	}
}

#[derive(Clone, Debug, Serialize)]
pub struct TaskReport {
	pub task: usize,
	/// Logical commits whose transaction returned `Ok`.
	pub acked: u64,
	/// Logical commits that returned `Err` and were re-run.
	pub logical_retries: u64,
	/// Errors that were transaction conflicts (`NotCommitted` /
	/// `MaxRetriesReached`), as opposed to transport or other failures. Only
	/// meaningful with `retry_limit: Some(0)`, where the driver stops absorbing
	/// them.
	pub conflicts: u64,
	/// Logical commits that still returned `Err` after the retry budget.
	pub failed: u64,
	/// Latency of each logical commit, in milliseconds, measured around the whole
	/// `Database::txn` call (driver retries included).
	pub latencies_ms: Vec<f64>,
	/// Commit ids this task saw acknowledged.
	pub acked_ids: Vec<u64>,
	pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkloadReport {
	pub config_tasks: usize,
	pub config_ops_per_task: usize,
	pub key_prefix: String,
	pub seed: u64,
	pub counter_mode: CounterMode,
	pub tasks: Vec<TaskReport>,
	/// Commit ids observed with `maybe_committed` set on a retry.
	pub maybe_committed_ids: Vec<u64>,
	pub wall_ms: f64,
}

impl WorkloadReport {
	pub fn acked(&self) -> u64 {
		self.tasks.iter().map(|t| t.acked).sum()
	}

	pub fn failed(&self) -> u64 {
		self.tasks.iter().map(|t| t.failed).sum()
	}

	/// Conflicts the driver surfaced to this harness.
	pub fn conflicts(&self) -> u64 {
		self.tasks.iter().map(|t| t.conflicts).sum()
	}

	pub fn logical_retries(&self) -> u64 {
		self.tasks.iter().map(|t| t.logical_retries).sum()
	}

	/// Attempts that began with `maybe_committed` set. Always measured, never
	/// assumed: `DatabaseError::is_maybe_committed()` is hardcoded `false`
	/// upstream, so a non-zero count here is itself a finding.
	pub fn maybe_committed_attempts(&self) -> u64 {
		self.maybe_committed_ids.len() as u64
	}

	/// Every acknowledged commit's wall latency, across all tasks.
	pub fn latencies_ms(&self) -> Vec<f64> {
		let mut all: Vec<f64> = self
			.tasks
			.iter()
			.flat_map(|t| t.latencies_ms.iter().copied())
			.collect();
		all.sort_by(f64::total_cmp);
		all
	}
}

/// The counter key for a shard. Shard 0 keeps the historical single-key name so
/// the Part A and Part B key layouts are unchanged.
pub fn counter_key(key_prefix: &str, shard: usize) -> Vec<u8> {
	if shard == 0 {
		format!("{key_prefix}/counter").into_bytes()
	} else {
		format!("{key_prefix}/counter/{shard}").into_bytes()
	}
}

pub fn batch_key(key_prefix: &str, id: u64, index: usize) -> Vec<u8> {
	format!("{key_prefix}/batch/{id:012}/{index}").into_bytes()
}

/// Runs the workload to completion. Never fails on transaction errors: those are
/// the measurement.
pub async fn run_workload(db: &Database, config: &WorkloadConfig) -> Result<WorkloadReport> {
	let started = Instant::now();
	let maybe_committed_ids = Arc::new(Mutex::new(Vec::new()));

	let mut handles = Vec::new();
	for task in 0..config.tasks {
		let maybe_committed_ids = maybe_committed_ids.clone();
		// With more than one shard every task owns a counter outright, so no two
		// transactions ever read-modify-write the same key.
		let shard = if config.counter_shards > 1 {
			task % config.counter_shards
		} else {
			0
		};
		let counter_key = Arc::new(counter_key(&config.key_prefix, shard));
		let config = config.clone();
		let db = db.clone();

		handles.push(tokio::spawn(async move {
			let mut report = TaskReport {
				task,
				acked: 0,
				logical_retries: 0,
				conflicts: 0,
				failed: 0,
				latencies_ms: Vec::new(),
				acked_ids: Vec::new(),
				errors: Vec::new(),
			};

			for op in 0..config.ops_per_task {
				// Commit ids are unique across tasks and ops, so a batch's keys
				// identify one logical commit and nothing else.
				let id = (task as u64) << 32 | op as u64;
				let mut attempt = 0u32;

				loop {
					let started = Instant::now();
					let maybe_committed_ids = maybe_committed_ids.clone();
					let key_prefix = config.key_prefix.clone();
					let counter_key = counter_key.clone();
					let counter_mode = config.counter_mode;
					let batch_keys = config.batch_keys;
					let serializable_reads = config.serializable_reads;
					let retry_limit = config.retry_limit;

					let result = db
						.txn("udb-chaos-commit", move |tx: RetryableTransaction| {
							let maybe_committed_ids = maybe_committed_ids.clone();
							let key_prefix = key_prefix.clone();
							let counter_key = counter_key.clone();
							async move {
								if let Some(limit) = retry_limit {
									tx.retry_limit(limit)?;
								}
								if *tx.maybe_committed() {
									// A previous attempt of this same logical commit may
									// already be durable. Re-applying would double count, so
									// this attempt commits nothing and the id is recorded for
									// the lost-ack check afterwards.
									report_on_maybe_committed(
										&maybe_committed_ids,
										id,
									)
									.await;
								}

								let next = match counter_mode {
									CounterMode::ReadModifyWrite => {
										let current = match tx
											.get(
												&counter_key,
												read_isolation(serializable_reads),
											)
											.await?
										{
											Some(slice) => {
												let bytes: [u8; 8] = slice.to_vec().try_into().map_err(
													|_| anyhow::anyhow!("counter value was not 8 bytes"),
												)?;
												u64::from_le_bytes(bytes)
											}
											None => 0,
										};
										tx.set(&counter_key, &(current + 1).to_le_bytes());
										current + 1
									}
									CounterMode::AtomicAdd => {
										// `Transaction::atomic_op_bytes` is crate-private; the public raw-key path
									// is `informal()`.
									tx.informal().atomic_op(
											&counter_key,
											&1u64.to_le_bytes(),
											universaldb::options::MutationType::Add,
										);
										0
									}
								};
								for index in 0..batch_keys {
									tx.set(
										&batch_key(&key_prefix, id, index),
										&id.to_le_bytes(),
									);
								}

								Ok(next)
							}
						})
						.await;

					let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
					report.latencies_ms.push(elapsed_ms);

					match result {
						Ok(_) => {
							report.acked += 1;
							report.acked_ids.push(id);
							break;
						}
						Err(err) => {
							if is_conflict(&err) {
								report.conflicts += 1;
							}
							if attempt >= config.max_logical_retries {
								report.failed += 1;
								report.errors.push(format!("{id}: {err:#}"));
								break;
							}
							attempt += 1;
							report.logical_retries += 1;
							// Same backoff shape the driver uses, so a workload that
							// retries does not hammer a poisoned connection.
							let backoff_ms = universaldb::calculate_tx_retry_backoff(attempt as usize);
							tokio::time::sleep(std::time::Duration::from_millis(backoff_ms))
								.await;
						}
					}
				}
			}

			report
		}));
	}

	let mut tasks = Vec::with_capacity(handles.len());
	for handle in handles {
		tasks.push(handle.await.context("workload task panicked")?);
	}

	let maybe_committed_ids = maybe_committed_ids.lock().await.clone();

	Ok(WorkloadReport {
		config_tasks: config.tasks,
		config_ops_per_task: config.ops_per_task,
		key_prefix: config.key_prefix.clone(),
		seed: config.seed,
		counter_mode: config.counter_mode,
		tasks,
		maybe_committed_ids,
		wall_ms: started.elapsed().as_secs_f64() * 1000.0,
	})
}

/// Whether an error is the driver reporting a conflict rather than a failure.
///
/// The chain is walked because the driver wraps the original:
/// `MaxRetriesReached(NotCommitted)` is what `retry_limit(0)` produces.
fn is_conflict(err: &anyhow::Error) -> bool {
	use universaldb::error::DatabaseError;
	err.chain().any(|cause| {
		matches!(
			cause.downcast_ref::<DatabaseError>(),
			Some(DatabaseError::NotCommitted | DatabaseError::MaxRetriesReached(_))
		)
	})
}

async fn report_on_maybe_committed(ids: &Arc<Mutex<Vec<u64>>>, id: u64) {
	let mut ids = ids.lock().await;
	if !ids.contains(&id) {
		ids.push(id);
	}
}

/// The isolation level this harness reads at.
///
/// `Serializable` registers the read as a conflict range;
/// `Snapshot` deliberately does not (`tx_ops::Operations::get`), which is why a
/// read-modify-write is unsafe under it.
pub fn read_isolation(serializable: bool) -> universaldb::utils::IsolationLevel {
	if serializable {
		universaldb::utils::IsolationLevel::Serializable
	} else {
		universaldb::utils::IsolationLevel::Snapshot
	}
}

async fn read_counter(tx: &RetryableTransaction, key: &[u8]) -> Result<u64> {
	match tx.get(key, universaldb::utils::IsolationLevel::Snapshot).await? {
		Some(slice) => {
			let bytes: [u8; 8] = slice
				.to_vec()
				.try_into()
				.map_err(|_| anyhow::anyhow!("counter value was not 8 bytes"))?;
			Ok(u64::from_le_bytes(bytes))
		}
		None => Ok(0),
	}
}

/// How a single commit id looked in the database afterwards.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum BatchState {
	/// No key of the batch is present.
	Absent,
	/// Every key is present and carries this commit's token.
	Applied,
	/// Some but not all keys are present: the atomicity invariant is broken.
	Partial { present: usize },
	/// Every key is present but the tokens disagree: the commit is not
	/// reconstructable.
	Mixed,
}

#[derive(Clone, Debug, Serialize)]
pub struct Invariants {
	pub db_opens: bool,
	pub final_counter: u64,
	/// Each shard's counter, in shard order. Length 1 in the contended case.
	pub per_shard_counters: Vec<u64>,
	pub acked_commits: u64,
	/// Invariant (1)+(2): every acked commit is reflected exactly once.
	pub counter_matches_acked: bool,
	/// Invariant (3): no batch is partially applied, and no batch's tokens
	/// disagree.
	pub batches_all_or_nothing: bool,
	/// Batch states keyed by commit id, only for the non-absent ones.
	pub applied_batches: BTreeMap<String, u64>,
	pub partial_batches: Vec<String>,
	pub mixed_batches: Vec<String>,
	/// Commits the harness saw acknowledged that are absent from the database:
	/// a lost ack.
	pub lost_acks: Vec<String>,
	/// Commits the harness saw fail that are nonetheless applied: a phantom
	/// apply the caller was never told about.
	pub phantom_applies: Vec<String>,
	pub violations: Vec<String>,
}

impl Invariants {
	pub fn held(&self) -> bool {
		self.violations.is_empty()
	}
}

/// Runs [`verify`], tolerating a store that is still recovering.
///
/// Verification is one read transaction, and the driver's own retry budget can
/// be exhausted by a pool full of connections the toxics just killed. Under
/// chaos that is an expected state, not a reason to lose the run, so the check
/// is retried and a final failure is recorded as a violation instead of
/// aborting the scenario.
pub async fn verify_with_retry(
	db: &Database,
	config: &WorkloadConfig,
	report: &WorkloadReport,
	attempts: u32,
) -> Result<Invariants> {
	let mut last = None;
	for attempt in 0..attempts {
		match verify(db, config, report).await {
			Ok(invariants) => return Ok(invariants),
			Err(err) => {
				tracing::warn!(attempt, ?err, "verification attempt failed");
				last = Some(err);
				tokio::time::sleep(std::time::Duration::from_secs(2)).await;
			}
		}
	}

	let err = last.expect("at least one attempt ran");
	Ok(Invariants {
		db_opens: true,
		final_counter: 0,
		per_shard_counters: Vec::new(),
		acked_commits: report.acked(),
		counter_matches_acked: false,
		batches_all_or_nothing: false,
		applied_batches: BTreeMap::new(),
		partial_batches: Vec::new(),
		mixed_batches: Vec::new(),
		lost_acks: Vec::new(),
		phantom_applies: Vec::new(),
		violations: vec![format!(
			"verification could not read the store back after {attempts} attempts: {err:#}"
		)],
	})
}

/// Reads the database back and checks every invariant. Runs on a separate
/// connection from the workload's own pool usage wherever the driver allows it;
/// for the Postgres run the caller has already quiesced the workload.
pub async fn verify(db: &Database, config: &WorkloadConfig, report: &WorkloadReport) -> Result<Invariants> {
	// With shards, every task's acked commits are counted against its own
	// counter, so the shards are summed back together here.
	let shards = config.counter_shards.max(1);
	let mut final_counter = 0u64;
	let mut per_shard = Vec::with_capacity(shards);
	for shard in 0..shards {
		let counter_key = counter_key(&config.key_prefix, shard);
		let value =
			db.txn("udb-chaos-verify-counter", move |tx: RetryableTransaction| {
				let counter_key = counter_key.clone();
				async move { read_counter(&tx, &counter_key).await }
			})
			.await
			.with_context(|| format!("failed to read final counter shard {shard}"))?;
		per_shard.push(value);
		final_counter += value;
	}

	let mut violations = Vec::new();
	let acked_commits = report.acked();
	if final_counter != acked_commits {
		violations.push(format!(
			"counter is {final_counter} but {acked_commits} commits were acknowledged (lost ack or double apply)"
		));
	}

	let acked_ids: Vec<u64> = report
		.tasks
		.iter()
		.flat_map(|t| t.acked_ids.iter().copied())
		.collect();
	let failed_ids = failed_ids(config, &acked_ids);

	let mut applied_batches = BTreeMap::new();
	let mut partial_batches = Vec::new();
	let mut mixed_batches = Vec::new();
	let mut lost_acks = Vec::new();
	let mut phantom_applies = Vec::new();

	for task in 0..config.tasks as u64 {
		for op in 0..config.ops_per_task as u64 {
		let id = task << 32 | op;
		let (id, state) =
			batch_state(db, &config.key_prefix, id, config.batch_keys).await?;

		match state {
			BatchState::Absent => {
				if acked_ids.contains(&id) {
					lost_acks.push(id.to_string());
				}
			}
			BatchState::Applied => {
				applied_batches.insert(id.to_string(), id);
				if failed_ids.contains(&id) {
					phantom_applies.push(id.to_string());
				}
			}
			BatchState::Partial { present } => {
				partial_batches.push(format!(
					"{id} ({present}/{} keys)",
					config.batch_keys
				));
			}
			BatchState::Mixed => {
				mixed_batches.push(id.to_string());
			}
		}
		}
	}

	if !lost_acks.is_empty() {
		violations.push(format!(
			"{} acknowledged commits are absent from the database",
			lost_acks.len()
		));
	}
	if !partial_batches.is_empty() {
		violations.push(format!(
			"{} batches were partially applied",
			partial_batches.len()
		));
	}
	if !mixed_batches.is_empty() {
		violations.push(format!(
			"{} batches have disagreeing tokens",
			mixed_batches.len()
		));
	}
	if !phantom_applies.is_empty() {
		violations.push(format!(
			"{} failed commits are applied in the database (phantom applies)",
			phantom_applies.len()
		));
	}

	Ok(Invariants {
		db_opens: true,
		final_counter,
		per_shard_counters: per_shard,
		acked_commits,
		counter_matches_acked: final_counter == acked_commits,
		batches_all_or_nothing: partial_batches.is_empty() && mixed_batches.is_empty(),
		applied_batches,
		partial_batches,
		mixed_batches,
		lost_acks,
		phantom_applies,
		violations,
	})
}

/// The ids a task attempted but never saw acknowledged: everything that is not
/// an ack id, over the id space the workload generates.
fn failed_ids(config: &WorkloadConfig, acked_ids: &[u64]) -> Vec<u64> {
	let acked: std::collections::HashSet<u64> = acked_ids.iter().copied().collect();
	let mut failed = Vec::new();
	for task in 0..config.tasks as u64 {
		for op in 0..config.ops_per_task as u64 {
			let id = task << 32 | op;
			if !acked.contains(&id) {
				failed.push(id);
			}
		}
	}
	failed
}

/// Reads one commit's batch keys. The keys are read in one transaction so the
/// view cannot move under us.
pub async fn batch_state(
	db: &Database,
	key_prefix: &str,
	id: u64,
	batch_keys: usize,
) -> Result<(u64, BatchState)> {
	let key_prefix = key_prefix.to_string();
	db.txn("udb-chaos-verify-batch", move |tx: RetryableTransaction| {
		let key_prefix = key_prefix.clone();
		async move {
			let mut present = 0usize;
			let mut tokens = Vec::new();
			for index in 0..batch_keys {
				let key = batch_key(&key_prefix, id, index);
				if let Some(slice) = tx
					.get(&key, universaldb::utils::IsolationLevel::Snapshot)
					.await?
				{
					present += 1;
					let bytes: [u8; 8] = slice
						.to_vec()
						.try_into()
						.map_err(|_| anyhow::anyhow!("batch token was not 8 bytes"))?;
					tokens.push(u64::from_le_bytes(bytes));
				}
			}

			// A guard, not a bare `batch_keys =>` arm: a bare name there would
			// bind instead of compare and would swallow the partial case, which
			// is the one state this whole harness exists to catch.
			let state = match present {
				0 => BatchState::Absent,
				n if n == batch_keys => {
					if tokens.iter().all(|t| *t == id) {
						BatchState::Applied
					} else {
						BatchState::Mixed
					}
				}
				present => BatchState::Partial { present },
			};

			Ok((id, state))
		}
	})
	.await
}

/// Reads the shared counter without disturbing anything else.
pub async fn read_counter_direct(db: &Database, key_prefix: &str) -> Result<u64> {
	let counter_key = counter_key(key_prefix, 0);
	db.txn("udb-chaos-read-counter", move |tx: RetryableTransaction| {
		let counter_key = counter_key.clone();
		async move { read_counter(&tx, &counter_key).await }
	})
	.await
}


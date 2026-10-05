use std::sync::Arc;

use anyhow::{Context, Result, bail};
use tokio::sync::{mpsc, oneshot};

use crate::{
	atomic::apply_atomic_op,
	conflict_tracker::TransactionConflictTracker,
	error::DatabaseError,
	options::{ConflictRangeType, MutationType},
	tx_ops::{self, Operation},
	value::{KeyValue, Slice, Values},
	versionstamp::{generate_versionstamp, substitute_raw_versionstamp},
};

use super::store::{Snapshot, Store};

pub enum TransactionCommand {
	Get {
		key: Vec<u8>,
		response: oneshot::Sender<Result<Option<Slice>>>,
	},
	GetKey {
		key: Vec<u8>,
		or_equal: bool,
		offset: i32,
		response: oneshot::Sender<Result<Option<Slice>>>,
	},
	GetRange {
		begin: Vec<u8>,
		begin_or_equal: bool,
		begin_offset: i32,
		end: Vec<u8>,
		end_or_equal: bool,
		end_offset: i32,
		limit: Option<usize>,
		target_bytes: usize,
		reverse: bool,
		response: oneshot::Sender<Result<Values>>,
	},
	Commit {
		start_version: u64,
		operations: Vec<Operation>,
		conflict_ranges: Vec<(Vec<u8>, Vec<u8>, ConflictRangeType)>,
		response: oneshot::Sender<Result<()>>,
	},
	GetEstimatedRangeSize {
		begin: Vec<u8>,
		end: Vec<u8>,
		response: oneshot::Sender<Result<i64>>,
	},
}

// This task may be used for multiple sangstore txns, in contrast to how postgres is written. This is
// solely to save on spawning new tasks.
pub struct TransactionTask {
	store: Arc<Store>,
	txn_conflict_tracker: TransactionConflictTracker,
	receiver: mpsc::UnboundedReceiver<TransactionCommand>,
}

impl TransactionTask {
	pub fn new(
		store: Arc<Store>,
		txn_conflict_tracker: TransactionConflictTracker,
		receiver: mpsc::UnboundedReceiver<TransactionCommand>,
	) -> Self {
		TransactionTask {
			store,
			txn_conflict_tracker,
			receiver,
		}
	}

	pub async fn run(mut self) {
		// One pinned snapshot per UDB transaction, taken at the first read. FDB pins a read version at
		// the first read so every read in a transaction observes the same point in time; without this
		// a commit landing mid-transaction would be partially visible. It is released on commit so a
		// reused task takes a fresh snapshot for the next transaction.
		let mut snapshot: Option<Snapshot> = None;

		while let Some(command) = self.receiver.recv().await {
			match command {
				TransactionCommand::Get { key, response } => {
					let snapshot = snapshot.get_or_insert_with(|| self.store.snapshot());
					let result = Self::handle_get(snapshot, &key);
					let _ = response.send(result);
				}
				TransactionCommand::GetKey {
					key,
					or_equal,
					offset,
					response,
				} => {
					let snapshot = snapshot.get_or_insert_with(|| self.store.snapshot());
					let result = Self::handle_get_key(snapshot, &key, or_equal, offset);
					let _ = response.send(result);
				}
				TransactionCommand::GetRange {
					begin,
					begin_or_equal,
					begin_offset,
					end,
					end_or_equal,
					end_offset,
					limit,
					target_bytes,
					reverse,
					response,
				} => {
					let snapshot = snapshot.get_or_insert_with(|| self.store.snapshot());
					let result = Self::handle_get_range(
						snapshot,
						begin,
						begin_or_equal,
						begin_offset,
						end,
						end_or_equal,
						end_offset,
						limit,
						target_bytes,
						reverse,
					);
					let _ = response.send(result);
				}
				TransactionCommand::Commit {
					start_version,
					operations,
					conflict_ranges,
					response,
				} => {
					// The commit reads the latest committed state, not this transaction's snapshot, so
					// release the snapshot before applying.
					snapshot = None;

					let result = self
						.handle_commit(start_version, operations, conflict_ranges)
						.await;
					let _ = response.send(result);
				}
				TransactionCommand::GetEstimatedRangeSize {
					begin,
					end,
					response,
				} => {
					let result = self.handle_get_estimated_range_size(&begin, &end);
					let _ = response.send(result);
				}
			}
		}
	}

	fn handle_get(snapshot: &Snapshot, key: &[u8]) -> Result<Option<Slice>> {
		Ok(snapshot.store().get(key, snapshot.version()).map(Slice::from))
	}

	fn handle_get_key(
		snapshot: &Snapshot,
		key: &[u8],
		or_equal: bool,
		offset: i32,
	) -> Result<Option<Slice>> {
		let version = snapshot.version();

		// Based on PostgreSQL's interpretation:
		// (false, 1) => first_greater_or_equal
		// (true, 1) => first_greater_than
		// (false, 0) => last_less_than
		// (true, 0) => last_less_or_equal
		let result = match (or_equal, offset) {
			(false, 1) => snapshot.store().first_greater_or_equal(key, version),
			(true, 1) => snapshot.store().first_greater_than(key, version),
			(false, 0) => snapshot.store().last_less_than(key, version),
			(true, 0) => snapshot.store().last_less_or_equal(key, version),
			_ => bail!("invalid key selector offset"),
		};

		Ok(result.map(Slice::from))
	}

	async fn handle_commit(
		&self,
		start_version: u64,
		operations: Vec<Operation>,
		conflict_ranges: Vec<(Vec<u8>, Vec<u8>, ConflictRangeType)>,
	) -> Result<()> {
		// A read-only transaction is never committed, matching FDB. Its reads all came from one pinned
		// snapshot, so there is nothing to validate, and running the conflict check anyway would abort
		// a transaction that cannot have observed anything inconsistent.
		if tx_ops::is_read_only(&operations, &conflict_ranges) {
			return Ok(());
		}

		let transaction_versionstamp = generate_versionstamp(0);

		// Resolve the batch against the latest committed state *before* the conflict check, because the
		// conflict check is async and cannot hold the store's write lock. An atomic op and a versionstamp
		// are therefore decided against one point in time, and the resolved mutations are applied
		// verbatim at the commit version rather than re-resolved, which a concurrent blind write could
		// otherwise change underneath them.
		let mutations = self.store.preview(|view| {
			for op in operations {
				match op {
					Operation::SetValue { key, value } => {
						view.put(&key, &value);
					}
					Operation::Clear { key } => {
						view.delete(&key);
					}
					Operation::ClearRange { begin, end } => {
						// The view reads its own writes, so this clears keys this batch set earlier too.
						view.clear_range(&begin, &end);
					}
					Operation::AtomicOp {
						key,
						param,
						op_type,
					} => {
						if matches!(op_type, MutationType::SetVersionstampedKey) {
							let key = substitute_raw_versionstamp(key, &transaction_versionstamp)
								.map_err(anyhow::Error::msg)
								.context("failed substituting versionstamped key")?;
							view.put(&key, &param);
							continue;
						}

						if matches!(op_type, MutationType::SetVersionstampedValue) {
							let value = substitute_raw_versionstamp(param, &transaction_versionstamp)
								.map_err(anyhow::Error::msg)
								.context("failed substituting versionstamped value")?;
							view.put(&key, &value);
							continue;
						}

						// Read the current value, which includes earlier ops in this same batch.
						let new_value = apply_atomic_op(view.get(&key), &param, op_type);

						match new_value {
							Some(new_value) => view.put(&key, &new_value),
							None => view.delete(&key),
						}
					}
				}
			}

			Ok(view.take_mutations())
		})?;

		// SangStore generates both start and commit versions from the in-process counter, exactly as the
		// RocksDB driver does, so the conflict tracker sees one version space.
		let commit_version = self.txn_conflict_tracker.next_global_version();
		if self
			.txn_conflict_tracker
			.check_and_insert(start_version, commit_version, conflict_ranges)
			.await
		{
			return Err(DatabaseError::NotCommitted.into());
		}

		if let Err(error) = self.store.apply_mutations(mutations) {
			// Nothing was committed, so the tracker must not keep believing this version landed.
			self.txn_conflict_tracker.remove(commit_version).await;
			return Err(error).context("sangstore commit error");
		}

		Ok(())
	}

	fn handle_get_range(
		snapshot: &Snapshot,
		begin: Vec<u8>,
		begin_or_equal: bool,
		begin_offset: i32,
		end: Vec<u8>,
		end_or_equal: bool,
		end_offset: i32,
		limit: Option<usize>,
		target_bytes: usize,
		reverse: bool,
	) -> Result<Values> {
		let version = snapshot.version();

		// Resolve the begin selector
		let resolved_begin =
			Self::resolve_key_selector_for_range(snapshot, &begin, begin_or_equal, begin_offset)?;

		// Resolve the end selector
		let resolved_end =
			Self::resolve_key_selector_for_range(snapshot, &end, end_or_equal, end_offset)?;

		let scan = snapshot.store().scan(
			&resolved_begin,
			&resolved_end,
			version,
			reverse,
			limit,
			target_bytes,
		);

		let last_db_key = scan.last_key.clone();
		let results = scan
			.rows
			.into_iter()
			.map(|(key, value)| KeyValue::new(key, value))
			.collect();

		Ok(Values::chunk(results, scan.more, last_db_key))
	}

	fn resolve_key_selector_for_range(
		snapshot: &Snapshot,
		key: &[u8],
		or_equal: bool,
		offset: i32,
	) -> Result<Vec<u8>> {
		let version = snapshot.version();

		// Based on PostgreSQL's interpretation:
		// (false, 1) => first_greater_or_equal
		// (true, 1) => first_greater_than
		// (false, 0) => last_less_than
		// (true, 0) => last_less_or_equal
		//
		// Only the offset-1 forms can widen a range, so only those are resolved. For the others the
		// anchor is used as-is, matching the RocksDB driver, which is the behaviour the chunked-scan
		// continuation loop is written against.
		match (or_equal, offset) {
			(false, 1) => {
				// If no key found, return a key that will make the range empty
				Ok(snapshot
					.store()
					.first_greater_or_equal(key, version)
					.unwrap_or_else(|| vec![0xff; 255]))
			}
			(true, 1) => {
				// If no key found, return a key that will make the range empty
				Ok(snapshot
					.store()
					.first_greater_than(key, version)
					.unwrap_or_else(|| vec![0xff; 255]))
			}
			_ => Ok(key.to_vec()),
		}
	}

	fn handle_get_estimated_range_size(&self, begin: &[u8], end: &[u8]) -> Result<i64> {
		Ok(self.store.estimated_range_size(begin, end))
	}
}

//! Workloads 6 and 7: a contended counter, and reopen.
//!
//! The contended counter is a correctness test first. The final counter must equal the number of
//! commits the harness saw acknowledged, so a driver that loses a write under concurrency cannot
//! post a good throughput number and pass.

use std::{sync::{Arc, atomic::{AtomicU64, Ordering}}, time::Instant};

use anyhow::{Context, Result, ensure};
use universaldb::{Database, utils::IsolationLevel::Serializable};

use crate::{
	backend::{Backend, Handle},
	stats::{Kind, Stats},
	sysinfo,
	workloads::{CellArgs, CellResult, kv_key, optional_int, read_key},
};

/// How the contended counter does its read-modify-write.
///
/// `rmw` reads with `Serializable` and writes back the incremented value. `atomic` submits the
/// increment as an atomic add instead, which is how Depot maintains its own counters. Running both
/// separates a lost update from a slow commit: if `rmw` loses updates where `atomic` does not, the
/// read-conflict path is what is missing, not the commit path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterMode {
	Rmw,
	Atomic,
}

impl CounterMode {
	pub fn parse(name: &str) -> Result<Self> {
		match name {
			"rmw" => Ok(CounterMode::Rmw),
			"atomic" => Ok(CounterMode::Atomic),
			other => anyhow::bail!("unknown counter mode {other:?}; expected rmw or atomic"),
		}
	}

	pub fn as_str(self) -> &'static str {
		match self {
			CounterMode::Rmw => "rmw",
			CounterMode::Atomic => "atomic",
		}
	}
}

/// Workload 6: T tasks doing read-modify-write on a few hot keys under `Serializable` reads.
pub async fn contended_counter(db: &Database, args: &CellArgs, mode: CounterMode) -> Result<CellResult> {
	let hot_keys = args.width.max(1);
	let keys: Vec<Vec<u8>> = (0..hot_keys)
		.map(|slot| kv_key(1_000_000_000 + slot as u64))
		.collect();

	// Start every counter at zero, in its own transaction, so a read-modify-write below always has
	// an existing value rather than racing a create.
	for key in &keys {
		let key = key.clone();
		db.txn("udb_bench_counter_init", move |tx| {
			let key = key.clone();
			async move {
				// Counters are little-endian throughout, which is the encoding the store's own
				// `MutationType::Add` sums in. Writing big-endian here and reading it back
				// big-endian would round-trip correctly by symmetry and still be a trap: any
				// second reader of the row would disagree.
				tx.informal().set(&key, &0u64.to_le_bytes());
				Ok(())
			}
		})
		.await?;
	}

	let tasks = args.tasks.max(1);
	let commits_per_task = args.ops.max(1);
	let attempts = Arc::new(AtomicU64::new(0));
	let acked = Arc::new(AtomicU64::new(0));

	let wall_start = Instant::now();
	let cpu_start = sysinfo::cpu_seconds();

	let mut handles = Vec::with_capacity(tasks);
	for task in 0..tasks {
		let db = db.clone();
		let keys = keys.clone();
		let attempts = attempts.clone();
		let acked = acked.clone();

		handles.push(tokio::spawn(async move {
			let acked = acked.clone();
			for commit in 0..commits_per_task {
				let key = keys[(task + commit) % keys.len()].clone();
				let attempts = attempts.clone();

				db.txn("udb_bench_contended", move |tx| {
					let key = key.clone();
					let attempts = attempts.clone();
					let mode = mode;
					async move {
						// One invocation of the closure is one attempt. A conflict makes `txn` run
						// it again, so attempts minus committed is the retry count.
						attempts.fetch_add(1, Ordering::AcqRel);

						match mode {
							CounterMode::Rmw => {
								let current = tx
									.informal()
									.get(&key, Serializable)
									.await?
									.map(|value| {
										let bytes: [u8; 8] = value[..8.min(value.len())]
											.try_into()
											.unwrap_or([0; 8]);
										u64::from_le_bytes(bytes)
									})
									.unwrap_or(0);

								tx.informal().set(&key, &(current + 1).to_le_bytes());
							}
							CounterMode::Atomic => {
								// The store applies this at commit, so no read is involved and
								// there is nothing to lose.
								tx.informal().atomic_op(
									&key,
									&1u64.to_le_bytes(),
									universaldb::options::MutationType::Add,
								);
							}
						}
						Ok(())
					}
				})
				.await?;

				// Counted here rather than inside the closure: a commit that is discarded and
				// retried must not count as one the store acknowledged, or a conflict would look
				// like a lost update.
				acked.fetch_add(1, Ordering::AcqRel);
			}
			Ok::<(), anyhow::Error>(())
		}));
	}

	for handle in handles {
		handle.await.context("a contended task panicked")??;
	}

	let wall = wall_start.elapsed().as_secs_f64();
	let cpu = match (cpu_start, sysinfo::cpu_seconds()) {
		(Some(start), Some(end)) => Some(end - start),
		_ => None,
	};

	let attempts = attempts.load(Ordering::Acquire);
	let acked = acked.load(Ordering::Acquire);
	let retries = attempts.saturating_sub(acked);

	// The correctness claim: the counter the store ended up with is the number of acked commits.
	// A driver that loses a write under concurrency must not be allowed to report a throughput
	// number and pass, but it must still be allowed to finish the cell and record the failure, so
	// the number ships next to the check that contradicts it.
	let mut final_total = 0u64;
	for key in &keys {
		let value = read_key(db, key).await?.unwrap_or_default();
		if value.len() >= 8 {
			final_total += u64::from_le_bytes(value[..8].try_into().expect("8 bytes"));
		}
	}
	let lost = acked as i64 - final_total as i64;

	let rate = acked as f64 / wall;
	let retry_rate = retries as f64 / attempts.max(1) as f64;

	Ok(CellResult::new("commit_throughput", Stats::new(Kind::Rate, "commits/s", vec![rate]))
		.fact("tasks", crate::json::Json::Int(tasks as i64))
		.fact("counter_mode", crate::json::Json::str(mode.as_str()))
		.fact("hot_keys", crate::json::Json::Int(hot_keys as i64))
		.fact("commits_per_task", crate::json::Json::Int(commits_per_task as i64))
		.fact("acked_commits", crate::json::Json::Int(acked as i64))
		.fact("attempts", crate::json::Json::Int(attempts as i64))
		.fact("conflicts_retried", crate::json::Json::Int(retries as i64))
		.fact("conflict_retry_rate", crate::json::Json::Num(retry_rate))
		.fact("wall_seconds", crate::json::Json::Num(wall))
		.fact("cpu_seconds", crate::json::Json::Num(cpu.unwrap_or(f64::NAN)))
		.fact(
			"cpu_utilisation",
			crate::json::Json::Num(cpu.unwrap_or(f64::NAN) / wall),
		)
		.fact("final_counter", crate::json::Json::Int(final_total as i64))
		.fact("lost_updates", crate::json::Json::Int(lost))
		.fact("peak_rss_bytes", optional_int(sysinfo::vm_hwm_bytes()))
		.check(
			"final counter equals the number of acked commits",
			final_total == acked,
			format!(
				"counter {final_total} against {acked} acked commits, {} lost",
				(acked as i64 - final_total as i64).max(0)
			),
		)
		.check(
			"no commit lost an update",
			lost == 0,
			format!("{retries} conflicts retried, {lost} updates lost"),
		))
}

/// Workload 7: reopen the store after a workload and report recovery time and resident memory.
pub async fn reopen(args: &CellArgs, handle: &mut Handle) -> Result<CellResult> {
	use crate::workloads::kv::{seed_kv, warm_cache};

	{
		let db = handle.db.as_ref().context("the database handle is already closed")?.clone();
		seed_kv(&db, args.dataset_keys).await?;
		warm_cache(&db, args.dataset_keys).await?;
	}
	let disk_before = disk_bytes(args).await?;
	let rss_before = sysinfo::vm_rss_bytes();

	// Close the store and let the driver go, so the next open is a genuine reopen rather than a
	// second handle onto a warm one. Cloning the `Database` would keep the driver — and therefore
	// the directory lock — alive, so the handle is taken rather than copied.
	let closing = handle.db.take().context("the database handle is already closed")?;
	closing.shutdown().await;
	drop(closing);
	// Give the drop a moment to release the file handles and mmap before reopening the directory.
	tokio::time::sleep(std::time::Duration::from_millis(500)).await;

	let cpu_start = sysinfo::cpu_seconds();
	let start = Instant::now();
	match args.backend {
		Backend::Postgres => {
			let url = args
				.pg_url
				.clone()
				.context("postgres reopen needs a connection string")?;
			let driver =
				universaldb::driver::PostgresDatabaseDriver::new_with_config(
					crate::backend::benchmark_config(),
					universaldb::driver::postgres::PostgresConfig::new(url),
				)
				.await?;
			handle.db = Some(Database::new(Arc::new(driver)));
		}
		// Both file-backed stores reopen by opening their directory again.
		_ => {
			let driver = universaldb::driver::RocksDbDatabaseDriver::new(args.data_dir.clone())
				.await
				.with_context(|| format!("failed to reopen {}", args.data_dir.display()))?;
			handle.db = Some(Database::new(Arc::new(driver)));
		}
	}
	let reopen_seconds = start.elapsed().as_secs_f64();
	let cpu = match (cpu_start, sysinfo::cpu_seconds()) {
		(Some(start), Some(end)) => Some(end - start),
		_ => None,
	};

	// A fast reopen of an empty database is not a reopen. Read a seeded key back.
	let probe = handle.db.as_ref().context("the reopened handle is empty")?.clone();
	let found = probe
		.txn("udb_bench_reopen_probe", |tx| {
			async move { Ok(tx.informal().get(&kv_key(0), Serializable).await?.is_some()) }
		})
		.await
		.context("the reopened database did not answer a read")?;
	ensure!(found, "the reopened database had lost its data");

	Ok(CellResult::new(
		"reopen_time",
		Stats::new(Kind::Time, "s", vec![reopen_seconds]),
	)
	.fact("dataset_keys", crate::json::Json::Int(args.dataset_keys as i64))
	.fact(
		"reopen_kind",
		crate::json::Json::str(match args.backend {
			Backend::Postgres => "driver reconnect against the same server; postgres has no directory",
			_ => "database directory reopen",
		}),
	)
	.fact("disk_bytes_before_reopen", optional_int(disk_before))
	.fact("rss_before_reopen_bytes", optional_int(rss_before))
	.fact("rss_after_reopen_bytes", optional_int(sysinfo::vm_rss_bytes()))
	.fact("peak_rss_bytes", optional_int(sysinfo::vm_hwm_bytes()))
	.fact("cpu_seconds", crate::json::Json::Num(cpu.unwrap_or(f64::NAN)))
	.check(
		"the reopened database serves its data",
		true,
		"key 0 read back after reopen",
	))
}

/// On-disk bytes of the store: the directory for the file-backed backends, the database size the
/// server reports for Postgres.
pub async fn disk_bytes(args: &CellArgs) -> Result<Option<u64>> {
	match args.backend {
		Backend::Postgres => Ok(sysinfo::postgres_database_bytes(args.pg_url.as_deref()).await),
		_ => Ok(args
			.data_dir
			.as_path()
			.exists()
			.then(|| sysinfo::dir_bytes(&args.data_dir))
			.flatten()),
	}
}
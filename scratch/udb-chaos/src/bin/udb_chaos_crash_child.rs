//! Part B, child half: a commit loop against an embedded database directory,
//! appending every acknowledged commit id to a separate fsync'd log.
//!
//! The parent SIGKILLs this process at a random moment. Because the ack log is a
//! different file from the database's own write-ahead log and is fsync'd on
//! every append, an id in that log is a durable promise the database must be
//! able to honour after the process dies.
//!
//! The process-crash / power-loss distinction matters for reading the results:
//! neither RocksDB's default `WriteOptions` nor a SangStore-style WAL fsync by
//! default, so an acknowledged write can legitimately be lost to a power cut.
//! A `SIGKILL` is not a power cut — the kernel keeps the pages the process
//! wrote, and only the process's own unsynced state dies — so under `SIGKILL`
//! an acknowledged commit that is missing afterwards is a real defect.
//!
//! The phase file is rewritten before every step, so the parent can report the
//! phase the process was in at the moment of the kill.

use std::{
	fs::OpenOptions,
	io::Write,
	path::PathBuf,
	time::Duration,
};

use anyhow::{Context, Result};
use udb_chaos::workload::{batch_key, counter_key};
use universaldb::{Database, RetryableTransaction};

const KEY_PREFIX: &str = "udb-chaos-crash";

#[derive(Debug)]
struct Args {
	db: PathBuf,
	ack_log: PathBuf,
	phase_file: PathBuf,
	max_commits: u64,
	seed: u64,
	/// Which embedded driver to commit into.
	driver: String,
	/// Keys per multi-key batch. A wider batch makes the commit itself longer,
	/// so a `SIGKILL` has a window it can actually land in.
	batch_keys: usize,
}

fn parse_args() -> Result<Args> {
	let mut db = None;
	let mut ack_log = None;
	let mut phase_file = None;
	let mut max_commits = 1_000u64;
	let mut seed = 20_260_928u64;
	let mut driver = "rocksdb".to_string();
	let mut batch_keys = udb_chaos::workload::BATCH_KEYS;

	let mut argv = std::env::args().skip(1);
	while let Some(arg) = argv.next() {
		let mut value = || {
			argv.next()
				.with_context(|| format!("`{arg}` needs a value"))
		};
		match arg.as_str() {
			"--db" => db = Some(PathBuf::from(value()?)),
			"--ack-log" => ack_log = Some(PathBuf::from(value()?)),
			"--phase-file" => phase_file = Some(PathBuf::from(value()?)),
			"--max-commits" => max_commits = value()?.parse().context("--max-commits")?,
			"--seed" => seed = value()?.parse().context("--seed")?,
			"--driver" => driver = value()?,
			"--batch-keys" => batch_keys = value()?.parse().context("--batch-keys")?,
			other => anyhow::bail!("unknown argument `{other}`"),
		}
	}

	Ok(Args {
		db: db.context("--db is required")?,
		ack_log: ack_log.context("--ack-log is required")?,
		phase_file: phase_file.context("--phase-file is required")?,
		max_commits,
		seed,
		driver,
		batch_keys,
	})
}

/// Overwrites the phase marker. Not fsync'd on purpose: the marker only says
/// where the process was, and the parent reads whatever the last write reached.
fn mark(path: &PathBuf, phase: &str) {
	let _ = std::fs::write(path, phase);
}

async fn read_counter(db: &Database) -> Result<u64> {
	let key = counter_key(KEY_PREFIX, 0);
	db.txn("udb-chaos-crash-read-counter", move |tx: RetryableTransaction| {
		let key = key.clone();
		async move {
			match tx
				.get(&key, universaldb::utils::IsolationLevel::Snapshot)
				.await?
			{
				Some(slice) => {
					let bytes: [u8; 8] =
						slice.to_vec().try_into().map_err(|_| anyhow::anyhow!("counter was not 8 bytes"))?;
					Ok(u64::from_le_bytes(bytes))
				}
				None => Ok(0),
			}
		}
	})
	.await
}

#[tokio::main]
async fn main() -> Result<()> {
	let args = parse_args()?;

	// The parent owns the driver choice and passes it down, so a run cannot
	// commit into one store and verify another.
	let db = match args.driver.as_str() {
		"rocksdb" => {
			let driver = universaldb::driver::RocksDbDatabaseDriver::new(args.db.clone())
				.await
				.context("opening rocksdb in child")?;
			Database::new(std::sync::Arc::new(driver))
		}
		"sangstore" => {
			let driver = universaldb::driver::SangStoreDatabaseDriver::new(args.db.clone())
				.await
				.context("opening sangstore in child")?;
			Database::new(std::sync::Arc::new(driver))
		}
		other => anyhow::bail!("unknown --driver `{other}`"),
	};

	let start_id = read_counter(&db).await?;
	tracing::info!(start_id, "child started");

	let mut ack_file = OpenOptions::new()
		.create(true)
		.append(true)
		.open(&args.ack_log)
		.context("opening ack log")?;

	mark(&args.phase_file, "ready");

	let mut rng = rand::rngs::StdRng::seed_from_u64(args.seed);
	use rand::{Rng, SeedableRng};

	for offset in 0..args.max_commits {
		let id = start_id + offset;

		mark(&args.phase_file, "txn_open");
		let prefix = KEY_PREFIX.to_string();
		let mut attempt = 0u32;
		let committed = loop {
			let prefix = prefix.clone();
			let result = db
				.txn("udb-chaos-crash-commit", move |tx: RetryableTransaction| {
					let prefix = prefix.clone();
					async move {
						let key = counter_key(&prefix, 0);
						let current = match tx
							.get(&key, universaldb::utils::IsolationLevel::Snapshot)
							.await?
						{
							Some(slice) => {
								let bytes: [u8; 8] = slice
									.to_vec()
									.try_into()
									.map_err(|_| anyhow::anyhow!("counter was not 8 bytes"))?;
								u64::from_le_bytes(bytes)
							}
							None => 0,
						};

						// The multi-key half of the commit: all-or-nothing is the
						// property under test across the kill.
						tx.set(&key, &(current + 1).to_le_bytes());
						for index in 0..args.batch_keys {
							tx.set(&batch_key(&prefix, id, index), &id.to_le_bytes());
						}

						Ok(())
					}
				})
				.await;

			match result {
				Ok(()) => break true,
				Err(err) => {
					if attempt >= 10 {
						tracing::warn!(id, ?err, "giving up on this commit id");
						break false;
					}
					attempt += 1;
					let backoff_ms =
						universaldb::calculate_tx_retry_backoff(attempt as usize);
					tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
				}
			}
		};

		if !committed {
			break;
		}

		// The window this harness exists for: the commit is durable, the ack is
		// not yet. A kill here is the "applied but never acknowledged" case,
		// which is allowed; it must not be a partial batch. The sleep widens
		// that window from a few instructions to a few milliseconds so the
		// parent's random kill can actually land inside it.
		mark(&args.phase_file, "post_commit_pre_log");
		let pre_log_delay_ms = rng.gen_range(0..=4);
		tokio::time::sleep(Duration::from_millis(pre_log_delay_ms)).await;

		writeln!(ack_file, "{id}")?;
		ack_file.flush()?;
		ack_file.sync_data()?;

		mark(&args.phase_file, "logged");

		// A little jitter so kills land at different points in the loop.
		let delay_ms = rng.gen_range(0..=10);
		tokio::time::sleep(Duration::from_millis(delay_ms)).await;
	}

	mark(&args.phase_file, "exhausted");
	tracing::info!(?args, "child finished its commit budget");
	Ok(())
}
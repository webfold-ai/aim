//! Workloads 1 to 3: point reads, range scans, small transactions.

use anyhow::{Result, ensure};
use universaldb::{
	Database, KeySelector, RangeOption,
	options::StreamingMode,
	utils::IsolationLevel::{Serializable, Snapshot},
};

use crate::{
	stats::{Kind, Stats},
	workloads::{CellArgs, CellResult, Rng, kv_key, kv_value},
};

/// Rows written per seeding transaction. Setup only, never measured.
const SEED_BATCH: u64 = 1000;

/// Writes `keys` key/value pairs in batched transactions.
pub async fn seed_kv(db: &Database, keys: u64) -> Result<()> {
	let mut index = 0u64;
	while index < keys {
		let end = (index + SEED_BATCH).min(keys);
		let batch: Vec<u64> = (index..end).collect();
		db.txn("udb_bench_seed", move |tx| {
			let batch = batch.clone();
			async move {
				for index in &batch {
					tx.informal().set(&kv_key(*index), &kv_value(*index));
				}
				Ok(())
			}
		})
		.await?;
		index = end;
	}
	Ok(())
}

/// Reads the whole dataset in order so every backend's measured passes start from a page cache
/// warmed the same way. The row count is returned and checked: a warm pass that silently read
/// nothing would make every later number look like a cache hit.
pub async fn warm_cache(db: &Database, keys: u64) -> Result<u64> {
	use futures_util::TryStreamExt;

	let mut seen = 0u64;
	let mut cursor = 0u64;
	while cursor < keys {
		let begin = kv_key(cursor);
		// Half-open [cursor, cursor + SEED_BATCH): the end selector is exclusive past the last
		// index the batch should return, so the count is checked exactly rather than by luck.
		let end = kv_key(cursor + SEED_BATCH - 1);
		let rows = db
			.txn("udb_bench_warm", move |tx| {
				let (begin, end) = (begin.clone(), end.clone());
				async move {
					let opt = RangeOption {
						begin: KeySelector::first_greater_or_equal(begin),
						end: KeySelector::first_greater_than(end),
						mode: StreamingMode::WantAll,
						..RangeOption::default()
					};
					let rows: Vec<_> = tx
						.informal()
						.get_ranges_keyvalues(opt, Snapshot)
						.try_collect()
						.await?;
					Ok(rows.len() as u64)
				}
			})
			.await?;
		seen += rows;
		cursor += SEED_BATCH;
	}
	Ok(seen)
}

/// Workload 1: random point reads of pre-seeded keys. The primary number is nanoseconds per read.
pub async fn point_get(db: &Database, args: &CellArgs) -> Result<CellResult> {
	seed_kv(db, args.dataset_keys).await?;
	let warmed = warm_cache(db, args.dataset_keys).await?;

	// One fixed draw order for every pass, so no pass is accidentally a different access pattern.
	let mut rng = Rng::new(0x5eed_0000 ^ args.dataset_keys);
	let indexes: Vec<u64> = (0..args.ops).map(|_| rng.below(args.dataset_keys)).collect();

	let mut samples = Vec::with_capacity(args.reps);
	for _ in 0..args.reps {
		let batch = indexes.clone();
		let start = std::time::Instant::now();
		let (found, mismatched) = db
			.txn("udb_bench_point_get", move |tx| {
				let indexes = batch.clone();
				async move {
					let mut found = 0u64;
					let mut mismatched = 0u64;
					for index in &indexes {
						if let Some(value) = tx.informal().get(&kv_key(*index), Serializable).await?
						{
							found += 1;
							if value.as_slice() != kv_value(*index).as_slice() {
								mismatched += 1;
							}
						}
					}
					Ok((found, mismatched))
				}
			})
			.await?;
		let elapsed = start.elapsed();

		ensure!(
			found == args.ops as u64,
			"only {found} of {} keys were found",
			args.ops
		);
		ensure!(
			mismatched == 0,
			"{mismatched} reads returned a value belonging to another key"
		);
		samples.push(elapsed.as_secs_f64() * 1e9 / args.ops as f64);
	}

	let mut primary = Stats::new(Kind::Time, "ns/read", samples.clone());
	let throughput: Vec<f64> = samples.iter().map(|ns| 1e9 / ns).collect();
	primary.drop_cold();

	Ok(CellResult::new("read_latency", primary)
		.extra("read_throughput", Stats::new(Kind::Rate, "reads/s", throughput))
		.fact("dataset_keys", crate::json::Json::Int(args.dataset_keys as i64))
		.fact("reads_per_pass", crate::json::Json::Int(args.ops as i64))
		.fact(
			"peak_rss_bytes",
			crate::workloads::optional_int(crate::sysinfo::vm_hwm_bytes()),
		)
		.check(
			"every seeded key read back its own value",
			true,
			format!("{} reads checked per pass", args.ops),
		)
		.check(
			"the warm pass saw the whole dataset",
			warmed == args.dataset_keys,
			format!("{warmed} of {} keys", args.dataset_keys),
		))
}

/// Workload 2: forward or reverse range scans returning a fixed number of keys, streamed with
/// `StreamingMode::Iterator` as the task specifies. The primary number is nanoseconds per key.
pub async fn range_scan(db: &Database, args: &CellArgs) -> Result<CellResult> {
	use futures_util::StreamExt;

	seed_kv(db, args.dataset_keys).await?;
	warm_cache(db, args.dataset_keys).await?;

	let count = args.scan_keys;
	ensure!(count > 0, "scan_keys must be greater than zero");

	let mut samples = Vec::with_capacity(args.reps);
	let mut rows_total = 0u64;
	for rep in 0..args.reps {
		// The start sweeps the dataset, so the scan is not one cached window read over and over.
		let mut rng = Rng::new(0x5ca7_0000 ^ args.dataset_keys ^ rep as u64);
		// The window has to fit inside the dataset, or a scan near the tail legitimately returns
		// fewer keys and the row-count check measures the harness rather than the store.
		let span = args.dataset_keys.saturating_sub(count as u64);
		let start_index = rng.below(span + 1);

		let begin = kv_key(start_index);
		let end = kv_key(start_index + count as u64 - 1);
		let reverse = args.reverse;

		let start = std::time::Instant::now();
		let (rows, bytes) = db
			.txn("udb_bench_range_scan", move |tx| {
				let (begin, end) = (begin.clone(), end.clone());
				async move {
					// The window is the same either way; `reverse` tells the driver to walk it
					// from the high end down. Swapping the selectors as well asks for a window
					// that contains nothing.
					let opt = RangeOption {
						begin: KeySelector::first_greater_or_equal(begin),
						end: KeySelector::first_greater_than(end),
						mode: StreamingMode::Iterator,
						reverse,
						..RangeOption::default()
					};

					let mut rows = 0u64;
					let mut bytes = 0u64;
					let informal = tx.informal();
					let mut stream = informal.get_ranges_keyvalues(opt, Snapshot);
					while let Some(row) = stream.next().await {
						let row = row?;
						rows += 1;
						bytes += (row.key().len() + row.value().len()) as u64;
						if rows >= count as u64 {
							break;
						}
					}
					Ok((rows, bytes))
				}
			})
			.await?;
		let elapsed = start.elapsed();

		rows_total += rows;
		samples.push(elapsed.as_secs_f64() * 1e9 / count as f64);
		let _ = bytes;
	}

	let expected = args.reps as u64 * count as u64;
	let mut primary = Stats::new(Kind::Time, "ns/key", samples);
	primary.drop_cold();

	Ok(CellResult::new("scan_latency", primary)
		.fact("dataset_keys", crate::json::Json::Int(args.dataset_keys as i64))
		.fact("keys_per_scan", crate::json::Json::Int(count as i64))
		.fact("reverse", crate::json::Json::Bool(args.reverse))
		.fact("streaming_mode", crate::json::Json::str("Iterator"))
		.fact("rows_returned_total", crate::json::Json::Int(rows_total as i64))
		.fact(
			"peak_rss_bytes",
			crate::workloads::optional_int(crate::sysinfo::vm_hwm_bytes()),
		)
		.check(
			"every scan returned exactly the requested number of keys",
			rows_total == expected,
			format!("{rows_total} rows over {} scans, expected {expected}", args.reps),
		))
}

/// Workload 3: single-key set-and-commit, and a ten-key batch commit. The primary number is
/// nanoseconds per commit.
pub async fn small_txn(db: &Database, args: &CellArgs) -> Result<CellResult> {
	seed_kv(db, args.dataset_keys.max(1000)).await?;

	let width = args.width.max(1);
	let commits_per_pass = args.ops.max(1);
	let mut counter = 0u64;
	let mut samples = Vec::with_capacity(args.reps);

	for _ in 0..args.reps {
		let start = std::time::Instant::now();
		for _ in 0..commits_per_pass {
			let first = counter;
			counter += width as u64;
			db.txn("udb_bench_small_txn", move |tx| {
				let first = first;
				async move {
					for offset in 0..width {
						let index = first + offset as u64;
						tx.informal().set(&kv_key(index), &kv_value(index));
					}
					Ok(())
				}
			})
			.await?;
		}
		samples.push(start.elapsed().as_secs_f64() * 1e9 / commits_per_pass as f64);
	}

	// A commit that reported success without writing is the failure worth catching, so the last
	// committed key is read back.
	let last_index = counter - 1;
	let probe_key = kv_key(last_index);
	let found = db
		.txn("udb_bench_small_txn_verify", move |tx| {
			let probe_key = probe_key.clone();
			async move {
				Ok(tx.informal().get(&probe_key, Serializable).await?.is_some())
			}
		})
		.await?;

	let throughput: Vec<f64> = samples.iter().map(|ns| 1e9 / ns).collect();
	let mut primary = Stats::new(Kind::Time, "ns/commit", samples);
	primary.drop_cold();

	Ok(CellResult::new("commit_latency", primary)
		.extra("commit_throughput", Stats::new(Kind::Rate, "commits/s", throughput))
		.fact("keys_per_commit", crate::json::Json::Int(width as i64))
		.fact("commits_per_pass", crate::json::Json::Int(commits_per_pass as i64))
		.fact("commits_total", crate::json::Json::Int((counter / width as u64) as i64))
		.fact(
			"peak_rss_bytes",
			crate::workloads::optional_int(crate::sysinfo::vm_hwm_bytes()),
		)
		.check(
			"a committed key is readable afterwards",
			found,
			format!("key {last_index} read back after commit"),
		))
}
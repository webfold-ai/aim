//! Part B, parent half: SIGKILL crash-recovery for embedded UniversalDB drivers.
//!
//! Each iteration spawns `udb-chaos-crash-child` against a database directory,
//! waits until the child is inside its commit loop, kills it with `SIGKILL` at a
//! random moment, and then reopens the directory and checks:
//!
//! 1. the database opens at all;
//! 2. every id in the fsync'd ack log is present — an acknowledged commit was
//!    not lost (this is the process-crash case, see the child module);
//! 3. no batch is partially applied, and no batch's tokens disagree;
//! 4. the counter never goes backwards across reopens;
//! 5. any commit that is applied but absent from the ack log is counted and
//!    reported rather than silently accepted.
//!
//! Then the torn-write analogue: the last WAL file is copied and either
//! truncated or bit-flipped, and the copy is reopened. For RocksDB there is no
//! `wal.log`, so this uses RocksDB's own `*.log` files and says so; SangStore's
//! `wal.log` case is recorded in RESULT.md as pending its driver.

use std::{
	collections::BTreeMap,
	path::{Path, PathBuf},
	process::{Child, Command, Stdio},
	time::{Duration, Instant},
};

use anyhow::{Context, Result};
use serde::Serialize;
use udb_chaos::{
	results::{self, Report, Scenario},
	workload::{BATCH_KEYS, BatchState, batch_state, read_counter_direct},
};

const KEY_PREFIX: &str = "udb-chaos-crash";

struct Args {
	db: PathBuf,
	work: PathBuf,
	iterations: u32,
	min_kill_ms: u64,
	max_kill_ms: u64,
	max_commits: u64,
	seed: u64,
	out: PathBuf,
	/// Which embedded driver the child and the verifier open.
	driver: String,
	/// Force the torn-write target file instead of picking the newest `*.log`.
	wal_file: Option<String>,
	/// Keys per multi-key batch, passed to the child and used by the checks.
	batch_keys: usize,
	/// Kill the moment the child reaches this phase instead of at a random
	/// delay. `txn_open` is the mid-commit window: with the default 4-key batch
	/// it is ~0.24 ms wide out of a ~7 ms loop, so random killing essentially
	/// never lands there (0 hits in 90 kills across the first two SangStore
	/// runs). Targeting the phase is how that window gets covered at all.
	kill_on_phase: Option<String>,
}

fn parse_args() -> Result<Args> {
	let mut db = PathBuf::from("/root/rivet-work/udb-chaos-crash-db");
	let mut work = PathBuf::from("/root/rivet-work/udb-chaos-crash-run");
	let mut iterations = 40u32;
	let mut min_kill_ms = 150u64;
	let mut max_kill_ms = 1_200u64;
	let mut max_commits = 500u64;
	let mut seed = 20_260_928u64;
	let mut out = PathBuf::from("results/udb-chaos/part-b");
	let mut driver = "rocksdb".to_string();
	let mut wal_file = None;
	let mut batch_keys = udb_chaos::workload::BATCH_KEYS;
	let mut kill_on_phase: Option<String> = None;

	let mut argv = std::env::args().skip(1);
	while let Some(arg) = argv.next() {
		let mut value = || {
			argv.next()
				.with_context(|| format!("`{arg}` needs a value"))
		};
		match arg.as_str() {
			"--db" => db = PathBuf::from(value()?),
			"--work" => work = PathBuf::from(value()?),
			"--iterations" => iterations = value()?.parse().context("--iterations")?,
			"--min-kill-ms" => min_kill_ms = value()?.parse().context("--min-kill-ms")?,
			"--max-kill-ms" => max_kill_ms = value()?.parse().context("--max-kill-ms")?,
			"--max-commits" => max_commits = value()?.parse().context("--max-commits")?,
			"--seed" => seed = value()?.parse().context("--seed")?,
			"--out" => out = PathBuf::from(value()?),
			"--driver" => driver = value()?,
			"--wal-file" => wal_file = Some(value()?),
			"--batch-keys" => batch_keys = value()?.parse().context("--batch-keys")?,
			"--kill-on-phase" => kill_on_phase = Some(value()?),
			other => anyhow::bail!("unknown argument `{other}`"),
		}
	}

	Ok(Args {
		db,
		work,
		iterations,
		min_kill_ms,
		max_kill_ms,
		max_commits,
		seed,
		out,
		driver,
		wal_file,
		batch_keys,
		kill_on_phase,
	})
}

#[derive(Clone, Debug, Serialize)]
struct IterationResult {
	index: u32,
	killed_after_ms: u64,
	/// The phase marker the child last wrote, i.e. where it was when the signal
	/// landed.
	phase_at_kill: String,
	child_exit_signal: Option<i32>,
	db_opened: bool,
	counter: u64,
	acked_in_log: usize,
	/// Acked ids absent from the database: a lost ack.
	lost_acks: Vec<u64>,
	/// Ids with 1..BATCH_KEYS keys present.
	partial_batches: Vec<u64>,
	/// Ids whose keys are all present but disagree.
	mixed_batches: Vec<u64>,
	/// Applied commits the ack log never recorded. Expected non-zero: that is
	/// the kill landing between commit and log fsync.
	unacked_applied: u64,
	counter_regressed: bool,
	violations: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
struct TornWriteCase {
	name: &'static str,
	mutation: &'static str,
	file: Option<String>,
	db_opened: bool,
	counter: Option<u64>,
	acked_in_log: usize,
	lost_acks: Vec<u64>,
	partial_batches: Vec<u64>,
	error: Option<String>,
}

fn child_binary() -> Result<PathBuf> {
	let exe = std::env::current_exe().context("current_exe")?;
	let candidate = exe
		.parent()
		.context("binary has no parent dir")?
		.join("udb-chaos-crash-child");
	if candidate.exists() {
		return Ok(candidate);
	}
	anyhow::bail!(
		"child binary not found at {}; build the whole crate first",
		candidate.display()
	)
}

fn read_acked(path: &Path) -> Result<Vec<u64>> {
	let text = match std::fs::read_to_string(path) {
		Ok(text) => text,
		Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
		Err(err) => return Err(err).context("reading ack log"),
	};

	let mut ids = Vec::new();
	for line in text.lines() {
		if line.trim().is_empty() {
			continue;
		}
		ids.push(line.trim().parse::<u64>().with_context(|| {
			format!("ack log line `{line}` is not a commit id")
		})?);
	}
	Ok(ids)
}

/// Opens an embedded driver on a directory.
///
/// `sangstore` gets `sync_on_commit: false`, which is its default and the
/// setting the task calls out: it matches RocksDB's default `WriteOptions`, so
/// the two are measured on the same durability footing (no fsync, process-crash
/// semantics only).
pub async fn open_embedded(driver_kind: &str, path: &Path) -> Result<universaldb::Database> {
	let driver: Box<dyn universaldb::driver::DatabaseDriver> = match driver_kind {
		"rocksdb" => Box::new(
			universaldb::driver::RocksDbDatabaseDriver::new(path.to_path_buf())
				.await
				.with_context(|| format!("opening rocksdb at {}", path.display()))?,
		),
		"sangstore" => Box::new(
			universaldb::driver::SangStoreDatabaseDriver::new(path.to_path_buf())
				.await
				.with_context(|| format!("opening sangstore at {}", path.display()))?,
		),
		other => anyhow::bail!("unknown embedded driver `{other}`"),
	};
	Ok(universaldb::Database::new(std::sync::Arc::from(driver)))
}

#[tokio::main]
async fn main() -> Result<()> {
	let args = parse_args()?;
	let _ = tracing_subscriber::fmt()
		.with_env_filter(
			tracing_subscriber::EnvFilter::try_from_default_env()
				.unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
		)
		.try_init();

	std::fs::create_dir_all(&args.work).context("creating work dir")?;
	std::fs::create_dir_all(&args.db).context("creating db dir")?;
	let ack_log = args.work.join("acked.log");
	if !ack_log.exists() {
		std::fs::write(&ack_log, "").context("creating ack log")?;
	}

	let binary = child_binary()?;
	let mut rng = rand::rngs::StdRng::seed_from_u64(args.seed);
	use rand::{Rng, SeedableRng};

	let mut iterations = Vec::new();
	let mut phases: BTreeMap<String, u32> = BTreeMap::new();
	// Iterations whose targeted phase was never observed before the deadline.
	let mut phase_misses: u32 = 0;
	let mut previous_counter: Option<u64> = None;
	let started = Instant::now();

	for index in 0..args.iterations {
		let phase_file = args.work.join(format!("phase-{index}"));
		let _ = std::fs::remove_file(&phase_file);

		let mut child: Child = Command::new(&binary)
			.arg("--db")
			.arg(&args.db)
			.arg("--ack-log")
			.arg(&ack_log)
			.arg("--phase-file")
			.arg(&phase_file)
			.arg("--max-commits")
			.arg(args.max_commits.to_string())
			.arg("--seed")
			.arg(args.seed.to_string())
			.arg("--driver")
			.arg(&args.driver)
			.arg("--batch-keys")
			.arg(args.batch_keys.to_string())
			.stdout(Stdio::null())
			.stderr(Stdio::null())
			.spawn()
			.context("spawning crash child")?;

		// Wait until the child is actually in its commit loop, so the kill lands
		// on a commit rather than on RocksDB's open.
		let ready_deadline = Instant::now() + Duration::from_secs(60);
		loop {
			if let Ok(marker) = std::fs::read_to_string(&phase_file) {
				let marker = marker.trim();
				if marker == "txn_open"
					|| marker == "post_commit_pre_log"
					|| marker == "logged"
					|| marker == "exhausted"
				{
					break;
				}
			}
			if Instant::now() >= ready_deadline {
				anyhow::bail!("child {index} never reached its commit loop");
			}
			tokio::time::sleep(Duration::from_millis(20)).await;
		}

		let started_killing = Instant::now();
		let mut kill_after_ms;
		let phase_at_kill;

		match &args.kill_on_phase {
			// Targeted kill: poll the marker and signal the instant it reaches
			// the phase. The deadline is the random-delay fallback, so an
			// iteration can never hang waiting for a phase the child skipped.
			Some(wanted) => {
				let deadline =
					Duration::from_millis(args.min_kill_ms.max(args.max_kill_ms).max(2_000));
				let mut seen = None;
				loop {
					if let Ok(marker) = std::fs::read_to_string(&phase_file) {
						let marker = marker.trim().to_string();
						if !marker.is_empty() {
							let hit = marker == *wanted;
							seen = Some(marker);
							if hit {
								break;
							}
						}
					}
					if started_killing.elapsed() >= deadline {
						break;
					}
					tokio::time::sleep(Duration::from_micros(200)).await;
				}
				kill_after_ms = started_killing.elapsed().as_millis() as u64;
				phase_at_kill = seen.unwrap_or_else(|| "unknown".into());
				if phase_at_kill != *wanted {
					phase_misses += 1;
				}
			}
			None => {
				kill_after_ms =
					rng.gen_range(args.min_kill_ms..=args.max_kill_ms.max(args.min_kill_ms));
				tokio::time::sleep(Duration::from_millis(kill_after_ms)).await;
				phase_at_kill = std::fs::read_to_string(&phase_file)
					.unwrap_or_else(|_| "unknown".into())
					.trim()
					.to_string();
			}
		}
		*phases.entry(phase_at_kill.clone()).or_default() += 1;

		child.kill().context("SIGKILL")?;
		let status = child.wait().context("waiting for killed child")?;

		let result = verify_once(
			args.batch_keys,
			index,
			kill_after_ms,
			phase_at_kill,
			status,
			&args.db,
			&ack_log,
			previous_counter,
			&args.driver,
		)
		.await?;
		previous_counter = Some(result.counter);
		tracing::info!(
			index,
			phase = %result.phase_at_kill,
			counter = result.counter,
			acked = result.acked_in_log,
			unacked_applied = result.unacked_applied,
			violations = ?result.violations,
			"iteration done"
		);
		iterations.push(result);
	}

	let mut crate_versions = BTreeMap::new();
	crate_versions.insert(
		"universaldb".into(),
		env!("CARGO_PKG_VERSION").to_string(),
	);
	let manifest = results::manifest(
		"UniversalDB RocksDB driver, SIGKILL crash recovery",
		if cfg!(debug_assertions) { "DEBUG" } else { "release" },
		crate_versions,
	);

	// Torn-write analogues, on copies so the primary database is untouched.
	let torn = torn_write_cases(
		&args.db,
		&ack_log,
		&args.driver,
		args.wal_file.as_deref(),
		args.batch_keys,
	)
	.await?;

	let totals = Totals::from_iterations(&iterations);
	print_summary(&iterations, &phases, &torn, &totals, &args.driver);
	if args.kill_on_phase.is_some() {
		println!("targeted phase `{phase}` missed in {phase_misses} iterations", phase = args.kill_on_phase.as_deref().unwrap_or(""));
	}

	let report = Report {
		manifest,
		scenario: Scenario {
			name: format!("sigkill-{}iterations", args.iterations),
			n: totals.commits_applied,
			warmup_ms: 0,
			measurement_ms: started.elapsed().as_millis() as u64,
			notes: Some(format!(
				"seed={} kill_window_ms={}..={} batch_keys={}",
				args.seed, args.min_kill_ms, args.max_kill_ms, args.batch_keys
			)),
		},
		summary: None,
		chaos: Some(serde_json::json!({
			"iterations": iterations,
			"kill_phase_histogram": phases,
			"kill_on_phase": args.kill_on_phase,
			"kill_on_phase_misses": phase_misses,
			"batch_keys": args.batch_keys,
			"torn_write": torn,
			"totals": totals,
		})),
		competing_log: None,
		schema_version: results::SCHEMA_VERSION,
	};
	// Named for the driver, so a directory holding several drivers' runs is
	// self-describing.
	report
		.write(&args.out.join(format!("part-b-{}.json", args.driver)))
		.context("writing part-b report")?;

	Ok(())
}

#[derive(Clone, Debug, Serialize)]
struct Totals {
	iterations: u32,
	kills: u32,
	db_open_failures: u32,
	commits_applied: u64,
	commits_acked: u64,
	unacked_applied: u64,
	lost_acks: u64,
	partial_batches: u64,
	mixed_batches: u64,
	counter_regressions: u32,
	violations: u64,
}

impl Totals {
	fn from_iterations(iterations: &[IterationResult]) -> Self {
		Self {
			iterations: iterations.len() as u32,
			kills: iterations.len() as u32,
			db_open_failures: iterations.iter().filter(|i| !i.db_opened).count() as u32,
			commits_applied: iterations.last().map(|i| i.counter).unwrap_or(0),
			commits_acked: iterations.last().map(|i| i.acked_in_log).unwrap_or(0) as u64,
			unacked_applied: iterations.iter().map(|i| i.unacked_applied).sum(),
			lost_acks: iterations.iter().map(|i| i.lost_acks.len() as u64).sum(),
			partial_batches: iterations.iter().map(|i| i.partial_batches.len() as u64).sum(),
			mixed_batches: iterations.iter().map(|i| i.mixed_batches.len() as u64).sum(),
			counter_regressions: iterations.iter().filter(|i| i.counter_regressed).count() as u32,
			violations: iterations.iter().map(|i| i.violations.len() as u64).sum(),
		}
	}
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
async fn verify_once(
	batch_keys: usize,
	index: u32,
	killed_after_ms: u64,
	phase_at_kill: String,
	status: std::process::ExitStatus,
	db_path: &Path,
	ack_log: &Path,
	previous_counter: Option<u64>,
	driver_kind: &str,
) -> Result<IterationResult> {
	use std::os::unix::process::ExitStatusExt;

	let acked = read_acked(ack_log)?;
	let mut result = IterationResult {
		index,
		killed_after_ms,
		phase_at_kill,
		child_exit_signal: status.signal(),
		db_opened: false,
		counter: 0,
		acked_in_log: acked.len(),
		lost_acks: Vec::new(),
		partial_batches: Vec::new(),
		mixed_batches: Vec::new(),
		unacked_applied: 0,
		counter_regressed: false,
		violations: Vec::new(),
	};

	let db = match open_embedded(driver_kind, db_path).await {
		Ok(db) => db,
		Err(err) => {
			result.violations.push(format!("database did not open: {err:#}"));
			return Ok(result);
		}
	};
	result.db_opened = true;

	let counter = read_counter_direct(&db, KEY_PREFIX)
		.await
		.context("reading counter after reopen")?;
	result.counter = counter;

	if let Some(previous) = previous_counter {
		if counter < previous {
			result.counter_regressed = true;
			result
				.violations
				.push(format!("counter went backwards: {previous} -> {counter}"));
		}
	}

	// Every applied id must have its whole batch: a kill cannot leave a subset.
	for id in 0..counter {
		let (_id, state) = batch_state(&db, KEY_PREFIX, id, batch_keys).await?;
		match state {
			BatchState::Applied => {}
			BatchState::Absent => {
				result
					.partial_batches
					.push(id);
				result.violations.push(format!(
					"counter is {counter} but batch {id} is absent entirely"
				));
			}
			BatchState::Partial { present } => {
				result.partial_batches.push(id);
				result.violations.push(format!(
					"batch {id} is partially applied ({present}/{BATCH_KEYS} keys)"
				));
			}
			BatchState::Mixed => {
				result.mixed_batches.push(id);
				result
					.violations
					.push(format!("batch {id} has disagreeing tokens"));
			}
		}
	}

	let acked_set: std::collections::HashSet<u64> = acked.iter().copied().collect();
	for id in &acked_set {
		if *id >= counter {
			result.lost_acks.push(*id);
		}
	}
	if !result.lost_acks.is_empty() {
		result.violations.push(format!(
			"{} acknowledged commits are absent after the kill",
			result.lost_acks.len()
		));
	}

	result.unacked_applied = counter.saturating_sub(acked_set.len() as u64);

	db.shutdown().await;
	drop(db);

	Ok(result)
}

async fn torn_write_cases(
	db_path: &Path,
	ack_log: &Path,
	driver_kind: &str,
	wal_file: Option<&str>,
	batch_keys: usize,
) -> Result<Vec<TornWriteCase>> {
	let acked = read_acked(ack_log)?;
	let wal = match wal_file {
		Some(name) => {
			let path = db_path.join(name);
			if path.exists() { Some(path) } else { None }
		}
		None => newest_wal(db_path),
	};

	let mut cases = Vec::new();

	// Truncate the tail of the last WAL file.
	cases.push(torn_write_case(
		"wal-tail-truncated",
		"truncated the last 32 bytes of the newest *.log file",
		db_path,
		&acked,
		wal.as_deref(),
		driver_kind,
		batch_keys,
		|bytes| {
			let len = bytes.len().saturating_sub(32);
			bytes.truncate(len);
		},
	)
	.await?);

	// Flip the last bit of the last WAL file.
	cases.push(torn_write_case(
		"wal-last-byte-flipped",
		"flipped the low bit of the final byte of the newest *.log file",
		db_path,
		&acked,
		wal.as_deref(),
		driver_kind,
		batch_keys,
		|bytes| {
			if let Some(last) = bytes.last_mut() {
				*last ^= 0x01;
			}
		},
	)
	.await?);

	Ok(cases)
}

fn newest_wal(db_path: &Path) -> Option<PathBuf> {
	let mut logs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(db_path)
		.ok()?
		.filter_map(|entry| {
			let entry = entry.ok()?;
		 let path = entry.path();
			if path.extension().and_then(|e| e.to_str()) != Some("log") {
				return None;
			}
			let modified = entry.metadata().ok()?.modified().ok()?;
			Some((modified, path))
		})
		.collect();
	logs.sort();
	logs.pop().map(|(_, path)| path)
}

async fn torn_write_case(
	name: &'static str,
	mutation: &'static str,
	db_path: &Path,
	acked: &[u64],
	wal: Option<&Path>,
	driver_kind: &str,
	batch_keys: usize,
	mutate: impl FnOnce(&mut Vec<u8>),
) -> Result<TornWriteCase> {
	let mut case = TornWriteCase {
		name,
		mutation,
		file: wal.map(|p| p.display().to_string()),
		db_opened: false,
		counter: None,
		acked_in_log: acked.len(),
		lost_acks: Vec::new(),
		partial_batches: Vec::new(),
		error: None,
	};

	let Some(wal) = wal else {
		case.error = Some("no *.log file in the database directory".into());
		return Ok(case);
	};

	// Copy the closed database, then damage the copy.
	let copy_root = db_path.with_extension("tornwal");
	let _ = std::fs::remove_dir_all(&copy_root);
	std::fs::create_dir_all(&copy_root).context("creating torn-write copy dir")?;
	for entry in std::fs::read_dir(db_path).context("reading db dir")? {
		let entry = entry?;
		let from = entry.path();
		if from.is_file() {
			std::fs::copy(&from, copy_root.join(entry.file_name()))
				.with_context(|| format!("copying {}", from.display()))?;
		}
	}

	let wal_name = wal.file_name().context("wal file has no name")?;
	let mut bytes = std::fs::read(copy_root.join(&wal_name))
		.with_context(|| format!("reading copied {}", wal_name.to_string_lossy()))?;
	mutate(&mut bytes);
	std::fs::write(copy_root.join(&wal_name), &bytes)
		.with_context(|| format!("writing mutated {}", wal_name.to_string_lossy()))?;

	match open_embedded(driver_kind, &copy_root).await {
		Ok(db) => {
			case.db_opened = true;
			case.counter = Some(
				read_counter_direct(&db, KEY_PREFIX)
					.await
					.context("reading counter from the mutated copy")?,
			);
			if let Some(counter) = case.counter {
				for id in acked {
					if *id >= counter {
						case.lost_acks.push(*id);
					}
				}
				for id in 0..counter {
					let (_id, state) = batch_state(&db, KEY_PREFIX, id, batch_keys).await?;
					match state {
						BatchState::Partial { .. } | BatchState::Absent => {
							case.partial_batches.push(id)
						}
						BatchState::Applied | BatchState::Mixed => {}
					}
				}
			}
			db.shutdown().await;
		}
		Err(err) => {
			// Refusing to open a damaged WAL is a legitimate outcome; silently
			// opening with data missing is not.
			case.error = Some(format!("{err:#}"));
		}
	}

	Ok(case)
}

fn print_summary(
	iterations: &[IterationResult],
	phases: &BTreeMap<String, u32>,
	torn: &[TornWriteCase],
	totals: &Totals,
	driver_kind: &str,
) {
	println!(
		"\n=== Part B: SIGKILL crash recovery, {} driver (DEBUG build) ===",
		driver_kind
	);
	println!(
		"iterations={} kills={} db_open_failures={}",
		totals.iterations, totals.kills, totals.db_open_failures
	);
	println!(
		"commits_applied={} acked_in_log={} applied_but_unacked={}",
		totals.commits_applied, totals.commits_acked, totals.unacked_applied
	);
	println!(
		"lost_acks={} partial_batches={} mixed_batches={} counter_regressions={} violations={}",
		totals.lost_acks,
		totals.partial_batches,
		totals.mixed_batches,
		totals.counter_regressions,
		totals.violations
	);
	println!("kill phase histogram:");
	for (phase, count) in phases {
		println!("  {phase:<24} {count}");
	}
	println!("torn-write analogues:");
	for case in torn {
		println!(
			"  {:<24} opened={} counter={:?} lost_acks={} partial={} error={:?}",
			case.name,
			case.db_opened,
			case.counter,
			case.lost_acks.len(),
			case.partial_batches.len(),
			case.error
		);
	}
	if totals.violations == 0 {
		println!(
			"RESULT: no invariant violations across {} iterations",
			iterations.len()
		);
	} else {
		println!("RESULT: {} invariant violations", totals.violations);
		for iteration in iterations {
			for violation in &iteration.violations {
				println!(
					"  iteration {} (kill phase {}): {violation}",
					iteration.index, iteration.phase_at_kill
				);
			}
		}
	}
}
//! udb-bench: one harness, every UniversalDB backend.
//!
//! One process launch runs one cell — one backend, one workload, one configuration — which is the
//! process isolation the method asks for: no backend can warm another's allocator, page cache or
//! connection pool, and a crash in one cannot take the other down. The runner interleaves backends
//! round-robin across launches; this binary just runs its cell and writes its JSON.

mod backend;
mod json;
mod keys;
mod ltx;
mod manifest;
mod stats;
mod sysinfo;
mod workloads;

use std::path::PathBuf;

use anyhow::{Context, Result, ensure};

use crate::{
	backend::Backend,
	json::Json,
	workloads::{CellArgs, Payload},
	workloads::concurrency::CounterMode,
};

/// Default observations per cell. The first pass is reported separately as the cold pass, so a cell
/// needs one more rep than the 15 observations the method asks for.
const DEFAULT_REPS: usize = 16;
const MIN_HOT_OBSERVATIONS: usize = 15;

const SCHEMA_VERSION: i64 = 1;

struct Args {
	backend: Backend,
	workload: String,
	data_dir: PathBuf,
	out: Option<PathBuf>,
	date: String,
	dataset_keys: u64,
	ops: usize,
	reps: usize,
	scan_keys: usize,
	reverse: bool,
	tasks: usize,
	width: usize,
	pages: u32,
	payload: Payload,
	pg_url: Option<String>,
	label: Option<String>,
	counter_mode: CounterMode,
	baseline_backend: Option<String>,
	baseline_value: Option<f64>,
	notes: Vec<String>,
}

fn parse_args() -> Result<Args> {
	let mut backend: Option<Backend> = None;
	let mut workload = None;
	let mut data_dir = None;
	let mut out = None;
	let mut date = None;
	let mut dataset_keys = 10_000u64;
	let mut ops = 0usize;
	let mut reps = DEFAULT_REPS;
	let mut scan_keys = 100usize;
	let mut reverse = false;
	let mut tasks = 1usize;
	let mut width = 1usize;
	let mut pages = 1u32;
	let mut payload = Payload::Random;
	let mut pg_url = None;
	let mut label = None;
	let mut counter_mode = CounterMode::Rmw;
	let mut baseline_backend = None;
	let mut baseline_value = None;
	let mut notes = Vec::new();

	let raw: Vec<String> = std::env::args().skip(1).collect();
	let mut idx = 0;
	while idx < raw.len() {
		let flag = raw[idx].as_str();
		let mut value = || -> Result<String> {
			idx += 1;
			raw.get(idx)
				.cloned()
				.with_context(|| format!("{flag} needs a value"))
		};
		match flag {
			"--backend" => backend = Some(Backend::parse(&value()?)?),
			"--workload" => workload = Some(value()?),
			"--data-dir" => data_dir = Some(PathBuf::from(value()?)),
			"--out" => out = Some(PathBuf::from(value()?)),
			"--date" => date = Some(value()?),
			"--dataset-keys" => dataset_keys = value()?.parse()?,
			"--ops" => ops = value()?.parse()?,
			"--reps" => reps = value()?.parse()?,
			"--scan-keys" => scan_keys = value()?.parse()?,
			"--reverse" => reverse = true,
			"--tasks" => tasks = value()?.parse()?,
			"--width" => width = value()?.parse()?,
			"--pages" => pages = value()?.parse()?,
			"--payload" => payload = Payload::parse(&value()?)?,
			"--pg-url" => pg_url = Some(value()?),
			"--label" => label = Some(value()?),
			"--counter-mode" => counter_mode = CounterMode::parse(&value()?)?,
			"--baseline-backend" => baseline_backend = Some(value()?),
			"--baseline-value" => baseline_value = Some(value()?.parse()?),
			"--note" => notes.push(value()?),
			"--help" | "-h" => {
				print_help();
				std::process::exit(0);
			}
			other => anyhow::bail!("unknown flag {other:?}; see --help"),
		}
		idx += 1;
	}

	let backend = backend.context("--backend is required")?;
	let workload = workload.context("--workload is required")?;

	// One directory per launch, so no two cells ever share a keyspace or a page cache.
	let data_dir = data_dir.unwrap_or_else(|| {
		PathBuf::from(format!(
			"bench-data/{}-{}-{}",
			backend.as_str(),
			workload,
			uuid::Uuid::new_v4().simple()
		))
	});

	Ok(Args {
		backend,
		workload,
		data_dir,
		out,
		date: date.unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string()),
		dataset_keys,
		ops,
		reps,
		scan_keys,
		reverse,
		tasks,
		width,
		pages,
		payload,
		pg_url,
		label,
		counter_mode,
		baseline_backend,
		baseline_value,
		notes,
	})
}

fn print_help() {
	println!(
		"udb-bench --backend <rocksdb|postgres|sangstore> --workload <name> [options]

workloads:
  point_get     random point reads over a seeded dataset
  range_scan    forward or reverse scans of a fixed key count
  small_txn     single-key and ten-key batch commits
  depot_commit  a Depot commit: DELTA chunks, PIDX rows, COMMITS, VTX, META/head, quota
  depot_read    PIDX lookups then DELTA chunk range reads
  contended_counter  concurrent read-modify-write on hot keys
  reopen        reopen the store and report recovery time and RSS

options:
  --dataset-keys N   dataset size (default 10000)
  --ops N            reads per pass, commits per pass, or commits per task
  --reps N           observations including the cold first pass (default {DEFAULT_REPS})
  --scan-keys N      keys returned per range scan (default 100)
  --reverse          run the range scan in reverse
  --tasks N          concurrent tasks for contended_counter
  --width N          keys per commit, commits in the read history, or hot counters
  --pages N          dirty pages per depot commit / pages per depot read
  --payload NAME     random (SYNTHETIC-RANDOM) or compressible (SYNTHETIC-COMPRESSIBLE)
  --data-dir PATH    database directory (default: a fresh one under bench-data/)
  --pg-url URL       use an existing postgres instead of starting a container
  --out PATH         where to write the result JSON
  --date YYYY-MM-DD  result directory date (default: today)
  --label TEXT       label for this cell
  --baseline-backend NAME --baseline-value F   record the baseline this number is compared against
  --note TEXT        a note recorded in the result (repeatable)"
	);
}

fn default_ops(workload: &str) -> usize {
	match workload {
		"point_get" => 10_000,
		"small_txn" => 200,
		"contended_counter" => 200,
		_ => 0,
	}
}

#[tokio::main]
async fn main() -> Result<()> {
	let mut args = parse_args()?;
	let _ = tracing_subscriber::fmt()
		.with_env_filter(
			tracing_subscriber::EnvFilter::try_from_default_env()
				.unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
		)
		.try_init();

	if args.ops == 0 {
		args.ops = default_ops(&args.workload);
	}
	ensure!(
		args.reps > MIN_HOT_OBSERVATIONS,
		"--reps must exceed {MIN_HOT_OBSERVATIONS} so at least that many hot observations survive \
		 the cold pass"
	);

	if args.backend != Backend::Postgres {
		std::fs::create_dir_all(&args.data_dir)
			.with_context(|| format!("failed to create data dir {}", args.data_dir.display()))?;
	}

	let mut handle = args.backend.open(&args.data_dir, args.pg_url.as_deref()).await?;
	if args.pg_url.is_none() {
		args.pg_url = handle.pg_connection.clone();
	}

	let cell = CellArgs {
		backend: args.backend,
		dataset_keys: args.dataset_keys,
		ops: args.ops,
		reps: args.reps,
		scan_keys: args.scan_keys,
		reverse: args.reverse,
		tasks: args.tasks,
		width: args.width,
		pages: args.pages,
		payload: args.payload,
		pg_url: args.pg_url.clone(),
		data_dir: args.data_dir.clone(),
	};

	let cpu_start = sysinfo::cpu_seconds();
	let wall_start = std::time::Instant::now();

	// The database is borrowed per arm rather than cloned up front: a `Database` clone keeps the
	// driver, and therefore the directory lock, alive, which would make the reopen workload
	// reopen a store this process still holds open.
	let result = match args.workload.as_str() {
		"point_get" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::kv::point_get(db, &cell).await
		}
		"range_scan" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::kv::range_scan(db, &cell).await
		}
		"small_txn" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::kv::small_txn(db, &cell).await
		}
		"depot_commit" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::depot::depot_commit(db, &cell).await
		}
		"depot_read" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::depot::depot_read(db, &cell).await
		}
		"contended_counter" => {
			let db = handle.db.as_ref().context("the database handle is closed")?;
			workloads::concurrency::contended_counter(db, &cell, args.counter_mode).await
		}
		"reopen" => workloads::concurrency::reopen(&cell, &mut handle).await,
		other => anyhow::bail!(
			"unknown workload {other:?}; expected point_get, range_scan, small_txn, depot_commit, \
			 depot_read, contended_counter or reopen"
		),
	}
	.with_context(|| format!("workload {} failed", args.workload))?;

	let wall_seconds = wall_start.elapsed().as_secs_f64();
	let cpu_seconds = match (cpu_start, sysinfo::cpu_seconds()) {
		(Some(start), Some(end)) => Some(end - start),
		_ => None,
	};
	let disk_bytes = workloads::concurrency::disk_bytes(&cell).await.unwrap_or(None);

	let cell_name = args.label.clone().unwrap_or_else(|| default_cell_name(&args, &cell));

	let document = Json::Obj(vec![
		("manifest".into(), manifest::build(args.backend.as_str(), &args.date)),
		(
			"scenario".into(),
			Json::Obj(vec![
				("name".into(), Json::str(cell_name.clone())),
				("workload".into(), Json::str(args.workload.clone())),
				("backend".into(), Json::str(args.backend.as_str())),
				("n".into(), Json::Int(args.ops as i64)),
				("warmup_ms".into(), Json::Int(0)),
				("measurement_ms".into(), Json::Int((wall_seconds * 1000.0) as i64)),
				(
					"notes".into(),
					if args.notes.is_empty() {
						Json::Null
					} else {
						Json::Arr(args.notes.iter().cloned().map(Json::Str).collect())
					},
				),
			]),
		),
		("summary".into(), result.primary.to_json()),
		("primary_metric".into(), Json::str(result.primary_name.clone())),
		(
			"extras".into(),
			Json::Arr(
				result
					.extras
					.iter()
					.map(|(name, stats)| {
						Json::Obj(vec![
							("name".into(), Json::str(name.clone())),
							("summary".into(), stats.to_json()),
						])
					})
					.collect(),
			),
		),
		(
			"facts".into(),
			Json::Obj(
				result
					.facts
					.iter()
					.cloned()
					.chain([
						(
							"cold_first_pass".to_string(),
							match result.cold {
								Some(cold) => Json::Num(cold),
								None => Json::Null,
							},
						),
						("wall_seconds".to_string(), Json::Num(wall_seconds)),
						(
							"cpu_seconds".to_string(),
							Json::Num(cpu_seconds.unwrap_or(f64::NAN)),
						),
						(
							"cpu_utilisation".to_string(),
							Json::Num(cpu_seconds.unwrap_or(f64::NAN) / wall_seconds),
						),
						("disk_bytes".to_string(), Json::opt_int(disk_bytes.map(|b| b as i64))),
						("data_dir".to_string(), Json::str(args.data_dir.display().to_string())),
					])
					.collect(),
			),
		),
		(
			"checks".into(),
			Json::Arr(
				result
					.checks
					.iter()
					.map(|check| {
						Json::Obj(vec![
							("name".into(), Json::str(check.name.clone())),
							("passed".into(), Json::Bool(check.passed)),
							("detail".into(), Json::str(check.detail.clone())),
						])
					})
					.collect(),
			),
		),
		(
			"competing_log".into(),
			competing_log(&args, &result),
		),
		("schema_version".into(), Json::Int(SCHEMA_VERSION)),
	]);

	let rendered = document.render();
	let out_path = args.out.clone().unwrap_or_else(|| {
		PathBuf::from(format!(
			"results/{}/{}/{}.json",
			args.workload, args.date, cell_name
		))
	});
	if let Some(parent) = out_path.parent() {
		std::fs::create_dir_all(parent)
			.with_context(|| format!("failed to create {}", parent.display()))?;
	}
	std::fs::write(&out_path, format!("{rendered}\n"))
		.with_context(|| format!("failed to write {}", out_path.display()))?;

	tracing::info!(
		cell = %cell_name,
		backend = args.backend.as_str(),
		checks_passed = result.all_checks_passed(),
		out = %out_path.display(),
		"cell complete"
	);
	println!("{}", out_path.display());
	Ok(())
}

/// The baseline this number is read against. No number ships without one.
fn competing_log(args: &Args, result: &workloads::CellResult) -> Json {
	match (&args.baseline_backend, args.baseline_value) {
		(Some(backend), Some(value)) => Json::Obj(vec![
			("backend".into(), Json::str(backend.clone())),
			("value".into(), Json::Num(value)),
			("metric".into(), Json::str(result.primary_name.clone())),
			("unit".into(), Json::str(result.primary.unit.clone())),
			("relative".into(), ratio(result.primary.mean(), value)),
		]),
		_ => Json::Null,
	}
}

fn ratio(mine: Option<f64>, baseline: f64) -> Json {
	match (mine, baseline) {
		(Some(mine), baseline) if baseline != 0.0 => Json::Num(mine / baseline),
		_ => Json::Null,
	}
}

fn default_cell_name(args: &Args, cell: &CellArgs) -> String {
	let mut parts = vec![args.backend.as_str().to_string()];
	match args.workload.as_str() {
		"point_get" => parts.push(format!("keys={}", cell.dataset_keys)),
		"range_scan" => {
			parts.push(format!("keys_per_scan={}", cell.scan_keys));
			parts.push(if cell.reverse { "reverse".into() } else { "forward".into() });
			parts.push(format!("dataset={}", cell.dataset_keys));
		}
		"small_txn" => parts.push(format!("keys_per_commit={}", cell.width)),
		"depot_commit" => parts.push(format!("pages={}", cell.pages)),
		"depot_read" => parts.push(format!("pages={}", cell.pages)),
		"contended_counter" => {
			parts.push(format!("tasks={}", cell.tasks));
			parts.push(format!("hot_keys={}", cell.width));
			parts.push(args.counter_mode.as_str().to_string());
		}
		"reopen" => parts.push(format!("keys={}", cell.dataset_keys)),
		other => parts.push(other.to_string()),
	}
	if args.workload == "depot_commit" || args.workload == "depot_read" {
		parts.push(match cell.payload {
			Payload::Random => "random".to_string(),
			Payload::Compressible => "compressible".to_string(),
		});
	}
	parts.join("__")
}
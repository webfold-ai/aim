//! Part A: network faults on the UniversalDB Postgres driver.
//!
//! Shape of a run:
//!
//! ```text
//! workload task ──> udb-chaos (Postgres driver) ──> toxic proxy ──> postgres:18
//! ```
//!
//! The driver is never modified: it is pointed at the proxy's address and the
//! proxy is pointed at the container. Every scenario swaps the toxics in place
//! and runs the same workload under its own key prefix, so the control row and
//! the fault rows are the same measurement on the same data shape.
//!
//! Usage:
//!
//! ```text
//! udb-chaos-pg --pg-url postgres://user:pw@127.0.0.1:15432/postgres?sslmode=disable \
//!              --out results/udb-chaos/part-a --tasks 4 --ops 40 --seed 20260928
//! ```

use std::{
	collections::BTreeMap,
	path::PathBuf,
	sync::Arc,
	time::Duration,
};

use anyhow::{Context, Result, bail};
use serde_json::json;
use udb_chaos::{
	results::{self, Report, Scenario, Summary},
	toxic_proxy::{BandwidthToxic, LatencyToxic, ResetPeerToxic, TimeoutToxic, ToxicProxy, Toxics},
	workload::{self, Invariants, WorkloadConfig, WorkloadReport},
};
use universaldb::Database;

/// A config carrying the compiled universaldb commit protocol version.
///
/// `RuntimeProtocols::default()` reports version 0 so a process that never
/// negotiated cannot silently reach the wire, which means the harness has to
/// supply the real version itself. Same shape as `tests/conflict_parity.rs`.
fn harness_config() -> rivet_config::Config {
	rivet_config::Config::from_root_with_build_meta(
		rivet_config::config::Root::default(),
		rivet_config::BuildMeta::default(),
		rivet_config::RuntimeProtocols {
			universaldb_commit: rivet_config::RuntimeProtocol::new(
				rivet_config::RuntimeProtocolKind::UniversaldbCommit,
				rivet_universaldb_commit::PROTOCOL_VERSION,
			),
			..Default::default()
		},
	)
}

struct Args {
	pg_url: String,
	out: PathBuf,
	tasks: usize,
	ops: usize,
	seed: u64,
	only: Option<String>,
	/// `postgres` runs the network-fault matrix; `rocksdb` runs the same
	/// workload against the embedded driver, which is the control the Postgres
	/// numbers need a baseline for.
	driver: String,
	db: Option<PathBuf>,
	/// Key namespace. A fresh one per run keeps a second run's counter from
	/// inheriting the first run's value.
	prefix: String,
	/// `rmw` or `atomic-add`: which counter mutation the workload uses.
	counter_mode: String,
	/// `snapshot` or `serializable`: whether reads register a conflict range.
	read_isolation: String,
	/// Per-transaction retry limit. `-1` leaves the driver's own limit alone;
	/// `0` surfaces the first conflict instead of absorbing it, which counts
	/// conflicts instead of inferring them.
	retry_limit: i32,
	/// How many counters the tasks share. `1` is fully contended; N gives each
	/// task its own counter, which removes shared-key contention.
	counter_shards: usize,
}

fn parse_args() -> Result<Args> {
	let mut pg_url = None;
	let mut out = PathBuf::from("results/udb-chaos/part-a");
	let mut tasks = 4usize;
	let mut ops = 40usize;
	let mut seed = 20_260_928u64;
	let mut only = None;
	let mut driver = "postgres".to_string();
	let mut db = None;
	let mut prefix = "udb-chaos".to_string();
	let mut counter_mode = "rmw".to_string();
	let mut read_isolation = "snapshot".to_string();
	let mut retry_limit = -1i32;
	let mut counter_shards = 1usize;

	let mut argv = std::env::args().skip(1);
	while let Some(arg) = argv.next() {
		let mut value = || {
			argv.next()
				.with_context(|| format!("`{arg}` needs a value"))
		};
		match arg.as_str() {
			"--pg-url" => pg_url = Some(value()?),
			"--out" => out = PathBuf::from(value()?),
			"--tasks" => tasks = value()?.parse().context("--tasks")?,
			"--ops" => ops = value()?.parse().context("--ops")?,
			"--seed" => seed = value()?.parse().context("--seed")?,
			"--only" => only = Some(value()?),
			"--driver" => driver = value()?,
			"--db" => db = Some(PathBuf::from(value()?)),
			"--prefix" => prefix = value()?,
			"--counter-mode" => counter_mode = value()?,
			"--read-isolation" => read_isolation = value()?,
			"--retry-limit" => retry_limit = value()?.parse().context("--retry-limit")?,
			"--counter-shards" => counter_shards = value()?.parse().context("--counter-shards")?,
			other => bail!("unknown argument `{other}`"),
		}
	}

	Ok(Args {
		pg_url: pg_url.context("--pg-url is required")?,
		out,
		tasks,
		ops,
		seed,
		only,
		driver,
		db,
		prefix,
		counter_mode,
		read_isolation,
		retry_limit,
		counter_shards,
	})
}

/// One row of the results table.
struct ScenarioCase {
	name: &'static str,
	toxics: Toxics,
}

fn scenarios() -> Vec<ScenarioCase> {
	vec![
		ScenarioCase {
			name: "control",
			toxics: Toxics::default(),
		},
		ScenarioCase {
			name: "latency-50ms",
			toxics: Toxics {
				latency: Some(LatencyToxic {
					latency_ms: 50,
					jitter_ms: 0,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "latency-50ms-jitter-20ms",
			toxics: Toxics {
				latency: Some(LatencyToxic {
					latency_ms: 50,
					jitter_ms: 20,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "latency-200ms",
			toxics: Toxics {
				latency: Some(LatencyToxic {
					latency_ms: 200,
					jitter_ms: 0,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "latency-200ms-jitter-50ms",
			toxics: Toxics {
				latency: Some(LatencyToxic {
					latency_ms: 200,
					jitter_ms: 50,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "bandwidth-64KiBps",
			toxics: Toxics {
				bandwidth: Some(BandwidthToxic {
					bytes_per_sec: 64 * 1024,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "bandwidth-16KiBps",
			toxics: Toxics {
				bandwidth: Some(BandwidthToxic {
					bytes_per_sec: 16 * 1024,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "reset-peer-5pct",
			toxics: Toxics {
				reset_peer: Some(ResetPeerToxic {
					probability: 0.05,
					seed: 20_260_928,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "reset-peer-20pct",
			toxics: Toxics {
				reset_peer: Some(ResetPeerToxic {
					probability: 0.20,
					seed: 20_260_928,
				}),
				..Default::default()
			},
		},
		ScenarioCase {
			name: "timeout-idle-2000ms",
			toxics: Toxics {
				timeout: Some(TimeoutToxic { idle_ms: 2_000 }),
				..Default::default()
			},
		},
	]
}

/// Opens a driver against `target`, retrying until the backend accepts.
///
/// `target` is a Postgres URL or, for `--driver rocksdb`, a directory.
async fn open_database(driver_kind: &str, target: &str, label: &str) -> Result<Database> {
	if driver_kind != "postgres" {
		let driver: Box<dyn universaldb::driver::DatabaseDriver> = match driver_kind {
			"rocksdb" => Box::new(
				universaldb::driver::RocksDbDatabaseDriver::new(PathBuf::from(target))
					.await
					.with_context(|| format!("opening rocksdb at {target}"))?,
			),
			"sangstore" => Box::new(
				universaldb::driver::SangStoreDatabaseDriver::new(PathBuf::from(target))
					.await
					.with_context(|| format!("opening sangstore at {target}"))?,
			),
			other => bail!("unknown driver `{other}`"),
		};
		tracing::info!(%label, driver = driver_kind, "embedded driver ready");
		return Ok(Database::new(Arc::from(driver)));
	}

	let deadline = std::time::Instant::now() + Duration::from_secs(120);
	let mut attempt = 0u32;
	loop {
		attempt += 1;
		match universaldb::driver::PostgresDatabaseDriver::new_with_config(
			harness_config(),
			universaldb::driver::postgres::PostgresConfig::new(target.to_string()),
		)
		.await
		{
			Ok(driver) => {
				tracing::info!(%label, attempt, "driver ready");
				return Ok(Database::new(Arc::new(driver)));
			}
			Err(err) => {
				if std::time::Instant::now() >= deadline {
					return Err(err.context(format!("opening driver for {label}")));
				}
				if attempt == 1 || attempt % 10 == 0 {
					tracing::warn!(%label, attempt, ?err, "driver open failed, retrying");
				}
				tokio::time::sleep(Duration::from_millis(500)).await;
			}
		}
	}
}

#[tokio::main]
async fn main() -> Result<()> {
	let _ = tracing_subscriber::fmt()
		.with_env_filter(
			tracing_subscriber::EnvFilter::try_from_default_env()
				.unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
		)
		.try_init();

	let args = parse_args()?;

	let upstream = url::Url::parse(&args.pg_url).context("parsing --pg-url")?;
	let host = upstream
		.host_str()
		.context("--pg-url has no host")?
		.to_string();
	let port = upstream.port().context("--pg-url has no port")?;
	let upstream_addr = format!("{host}:{port}")
		.parse()
		.with_context(|| format!("resolving upstream {host}:{port}"))?;

	// The proxy only exists for the network-fault matrix. The embedded driver has
	// no socket to break, so it runs the same workload through the same
	// invariants with no proxy in front of it.
	let proxy = if args.driver == "postgres" {
		Some(
			ToxicProxy::spawn(upstream_addr, Toxics::default())
				.await
				.context("spawning toxic proxy")?,
		)
	} else {
		None
	};
	let proxy_url = match &proxy {
		Some(proxy) => {
			let mut proxied = upstream.clone();
			proxied
				.set_host(Some("127.0.0.1"))
				.context("rewriting url host")?;
			proxied
				.set_port(Some(proxy.listen_addr().port()))
				.map_err(|()| anyhow::anyhow!("could not rewrite url port"))?;
			let url = proxied.to_string();
			tracing::info!(
				listen = %proxy.listen_addr(),
				upstream = %upstream_addr,
				"toxic proxy up"
			);
			url
		}
		None => args
			.db
			.clone()
			.context("--db is required for --driver rocksdb")?
			.display()
			.to_string(),
	};

	let mut rows = Vec::new();
	let mut reports = Vec::new();

	for case in scenarios() {
		if let Some(only) = &args.only {
			if only != case.name {
				continue;
			}
		}

		let connections_before = proxy
			.as_ref()
			.map(|proxy| proxy.connections_accepted())
			.unwrap_or(0);
		if let Some(proxy) = &proxy {
			proxy.set_toxics(case.toxics).await;
		}
		tracing::info!(scenario = case.name, toxics = case.toxics.label(), "scenario start");

		let config = WorkloadConfig {
			tasks: args.tasks,
			ops_per_task: args.ops,
			key_prefix: format!(
				"{}/{}/{}/{}/rl{}/shards{}/{}",
				args.prefix,
				args.driver,
				args.counter_mode,
				args.read_isolation,
				args.retry_limit,
				args.counter_shards,
				case.name
			),
			max_logical_retries: 5,
			seed: args.seed,
			batch_keys: udb_chaos::workload::BATCH_KEYS,
			counter_shards: args.counter_shards,
			retry_limit: if args.retry_limit < 0 {
				None
			} else {
				Some(args.retry_limit)
			},
			serializable_reads: match args.read_isolation.as_str() {
				"serializable" => true,
				"snapshot" => false,
				other => bail!("unknown --read-isolation `{other}`"),
			},
			counter_mode: match args.counter_mode.as_str() {
				"atomic-add" => udb_chaos::workload::CounterMode::AtomicAdd,
				"rmw" => udb_chaos::workload::CounterMode::ReadModifyWrite,
				other => bail!("unknown --counter-mode `{other}`"),
			},
		};

		let db = open_database(&args.driver, &proxy_url, case.name).await?;
		let workload_report = workload::run_workload(&db, &config).await?;
		// Verification reads through the same database handle, with the toxics
		// removed first. It is deliberately *not* a second driver instance:
		// `Database::new` spawns a heartbeat task holding a clone of the handle,
		// so the first instance is never actually dropped, and opening a second
		// instance of the embedded driver on the same directory in one process
		// hands two writers one WAL. Reads through the live handle cannot have
		// that problem, and for Postgres a fresh instance would also contend for
		// the exclusive leader lease.
		if let Some(proxy) = &proxy {
			proxy.set_toxics(Toxics::default()).await;
		}
		tokio::time::sleep(Duration::from_millis(200)).await;

		let invariants =
			workload::verify_with_retry(&db, &config, &workload_report, 6).await?;
		db.shutdown().await;
		drop(db);

		let connections = proxy
			.as_ref()
			.map(|proxy| proxy.connections_accepted())
			.unwrap_or(0)
			- connections_before;
		let row = summarize(&case, &workload_report, &invariants, connections);
		print_row(&row);

		let mut crate_versions = BTreeMap::new();
		crate_versions.insert(
			"universaldb".into(),
			env!("CARGO_PKG_VERSION").to_string(),
		);
		let manifest = results::manifest(
			"UniversalDB Postgres driver (postgres:18) behind a toxic TCP proxy",
			if cfg!(debug_assertions) { "DEBUG" } else { "release" },
			crate_versions,
		);

		let report = Report {
			manifest,
			scenario: Scenario {
				name: case.name.to_string(),
				n: workload_report.acked() + workload_report.failed(),
				warmup_ms: 0,
				measurement_ms: workload_report.wall_ms.round() as u64,
				notes: Some(format!(
					"toxics={} seed={} connections_through_proxy={connections}",
					case.toxics.label(),
					args.seed
				)),
			},
			summary: Summary::from_sorted(&workload_report.latencies_ms(), "ms"),
			chaos: Some(chaos_json(&row, &workload_report, &invariants)),
			competing_log: Some(json!({
				"control_scenario": "control",
				"control_p50_ms": rows
					.iter()
					.find(|r: &&Row| r.scenario == "control")
					.map(|r| r.p50_ms),
			})),
			schema_version: results::SCHEMA_VERSION,
		};
		report
			.write(&args.out.join(format!("{}.json", case.name)))
			.context("writing scenario report")?;
		reports.push(report);

		rows.push(row);
	}

	let table = serde_json::to_string_pretty(
		&rows
			.iter()
			.map(|row| serde_json::to_value(row).expect("row is serializable"))
			.collect::<Vec<_>>(),
	)?;
	std::fs::create_dir_all(&args.out).context("creating out dir")?;
	std::fs::write(args.out.join("part-a-table.json"), format!("{table}\n"))
		.context("writing part-a-table.json")?;

	println!("\n=== Part A: network faults on the {} driver (DEBUG build, correctness not speed) ===", args.driver);
	println!(
		"{:<28} {:>8} {:>8} {:>9} {:>9} {:>9} {:>9} {:>8}",
		"scenario", "acked", "failed", "retries", "p50ms", "p99ms", "maxms", "conns"
	);
	for row in &rows {
		println!(
			"{:<28} {:>8} {:>8} {:>9} {:>9.2} {:>9.2} {:>9.2} {:>8}",
			row.scenario,
			row.acked,
			row.failed,
			row.logical_retries,
			row.p50_ms,
			row.p99_ms,
			row.max_ms,
			row.proxy_connections
		);
	}
	for row in &rows {
		println!(
			"{:<28} invariants_held={} counter={} acked={} {}",
			row.scenario,
			row.invariants_held,
			row.final_counter,
			row.acked,
			if row.violations.is_empty() {
				String::new()
			} else {
				format!("violations={:?}", row.violations)
			}
		);
	}

	let _ = &reports;
	Ok(())
}

#[derive(Clone, Debug, serde::Serialize)]
struct Row {
	scenario: String,
	toxics: String,
	acked: u64,
	failed: u64,
	logical_retries: u64,
	conflicts: u64,
	maybe_committed_attempts: u64,
	p50_ms: f64,
	p99_ms: f64,
	max_ms: f64,
	mean_ms: f64,
	proxy_connections: u64,
	final_counter: u64,
	invariants_held: bool,
	violations: Vec<String>,
	lost_acks: usize,
	phantom_applies: usize,
	partial_batches: usize,
	mixed_batches: usize,
}

fn summarize(
	case: &ScenarioCase,
	report: &WorkloadReport,
	invariants: &Invariants,
	proxy_connections: u64,
) -> Row {
	let latencies = report.latencies_ms();
	let p50 = results::percentile(&latencies, 0.50);
	let p99 = results::percentile(&latencies, 0.99);
	let max = latencies.last().copied().unwrap_or(0.0);
	let mean = if latencies.is_empty() {
		0.0
	} else {
		latencies.iter().sum::<f64>() / latencies.len() as f64
	};

	Row {
		scenario: case.name.to_string(),
		toxics: case.toxics.label(),
		acked: report.acked(),
		failed: report.failed(),
		logical_retries: report.logical_retries(),
		conflicts: report.conflicts(),
		maybe_committed_attempts: report.maybe_committed_attempts(),
		p50_ms: p50,
		p99_ms: p99,
		max_ms: max,
		mean_ms: mean,
		proxy_connections,
		final_counter: invariants.final_counter,
		invariants_held: invariants.held(),
		violations: invariants.violations.clone(),
		lost_acks: invariants.lost_acks.len(),
		phantom_applies: invariants.phantom_applies.len(),
		partial_batches: invariants.partial_batches.len(),
		mixed_batches: invariants.mixed_batches.len(),
	}
}

fn chaos_json(row: &Row, report: &WorkloadReport, invariants: &Invariants) -> serde_json::Value {
	json!({
		"seed": report.seed,
		"wall_ms": report.wall_ms,
		"invariants": invariants,
		"errors_sample": report
			.tasks
			.iter()
			.flat_map(|t| t.errors.iter().take(3))
			.take(6)
			.collect::<Vec<_>>(),
		"row": row,
	})
}

fn print_row(row: &Row) {
	tracing::info!(
		scenario = %row.scenario,
		acked = row.acked,
		failed = row.failed,
		retries = row.logical_retries,
		p50_ms = row.p50_ms,
		p99_ms = row.p99_ms,
		invariants_held = row.invariants_held,
		"scenario done"
	);
}
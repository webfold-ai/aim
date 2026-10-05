//! Client-side harness for the Rivet e2e bench (task rivete2e).
//!
//! Modes:
//!   coldstart --trials N [--actor bench|benchdb]   time request->first byte for a sleeping actor
//!   memory    --counts 1,100,1000,5000             RSS vs number of idle actors
//!   commits   --rows 1,10,100 --reps N             per-commit rows/bytes (client-observed)
//!   probe                                          dump actor/namespace/envoy state for debugging

use std::{
	collections::BTreeMap,
	process::Stdio,
	time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::{process::Command, time::sleep};

const TOKEN: &str = "default";
const NAMESPACE: &str = "default";
const POOL: &str = "default";

struct Client {
	endpoint: String,
	http: reqwest::Client,
}

impl Client {
	fn new(endpoint: String) -> Self {
		Self {
			endpoint,
			http: reqwest::Client::builder()
				.pool_max_idle_per_host(16)
				.build()
				.expect("build reqwest client"),
		}
	}

	async fn create_namespace(&self) -> Result<()> {
		let response = self
			.http
			.post(format!("{}/namespaces", self.endpoint))
			.bearer_auth(TOKEN)
			.json(&json!({"name": NAMESPACE, "display_name": "Default"}))
			.send()
			.await?;
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		if !status.is_success()
			&& !body.contains("already_exists")
			&& !body.contains("name_not_unique")
		{
			bail!("create namespace failed with {status}: {body}");
		}
		Ok(())
	}

	async fn create_actor(&self, name: &str, key: &str) -> Result<String> {
		let response = self
			.http
			.post(format!("{}/actors", self.endpoint))
			.query(&[("namespace", NAMESPACE)])
			.bearer_auth(TOKEN)
			.json(&json!({
				"name": name,
				"runner_name_selector": POOL,
				"key": key,
				"input": null,
				"datacenter": null,
				"crash_policy": "destroy",
			}))
			.send()
			.await?;
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		if !status.is_success() {
			bail!("create actor `{name}` failed with {status}: {body}");
		}
		let value: Value = serde_json::from_str(&body)?;
		value["actor"]["actor_id"]
			.as_str()
			.map(str::to_owned)
			.with_context(|| format!("no actor_id in response: {body}"))
	}

	async fn get_actor(&self, actor_id: &str) -> Result<Value> {
		let response = self
			.http
			.get(format!("{}/actors", self.endpoint))
			.query(&[("namespace", NAMESPACE), ("actor_ids", actor_id), ("limit", "1")])
			.bearer_auth(TOKEN)
			.send()
			.await?;
		let body = response.text().await?;
		let value: Value = serde_json::from_str(&body)?;
		value["actors"]
			.get(0)
			.cloned()
			.with_context(|| format!("actor {actor_id} not found: {body}"))
	}

	async fn is_sleeping(&self, actor_id: &str) -> Result<bool> {
		let actor = self.get_actor(actor_id).await?;
		Ok(actor["sleep_ts"].is_number() && actor["connectable_ts"].is_null())
	}

	/// Sends an action and returns the time until the response head (first byte) arrived.
	async fn action_time(&self, actor_id: &str, action: &str, args: Value) -> Result<Duration> {
		let url = format!("{}/gateway/{actor_id}/action/{action}", self.endpoint);
		let started = Instant::now();
		let response = self
			.http
			.post(url)
			.header("x-rivet-token", TOKEN)
			.header("x-rivet-encoding", "json")
			.header("content-type", "application/json")
			.body(action_body(args))
			.send()
			.await?;
		let elapsed = started.elapsed();
		let status = response.status();
		if !status.is_success() {
			let body = response.text().await.unwrap_or_default();
			bail!("action {action} failed with {status}: {body}");
		}
		Ok(elapsed)
	}

	async fn action(&self, actor_id: &str, action: &str, args: Value) -> Result<String> {
		let url = format!("{}/gateway/{actor_id}/action/{action}", self.endpoint);
		let response = self
			.http
			.post(url)
			.header("x-rivet-token", TOKEN)
			.header("x-rivet-encoding", "json")
			.header("content-type", "application/json")
			.body(action_body(args))
			.send()
			.await?;
		let status = response.status();
		let body = response.text().await?;
		if !status.is_success() {
			bail!("action {action} failed with {status}: {body}");
		}
		Ok(body)
	}

	async fn sleep_actor(&self, actor_id: &str) -> Result<()> {
		let response = self
			.http
			.post(format!("{}/actors/{actor_id}/sleep", self.endpoint))
			.query(&[("namespace", NAMESPACE)])
			.bearer_auth(TOKEN)
			.json(&json!({}))
			.send()
			.await?;
		let status = response.status();
		let body = response.text().await.unwrap_or_default();
		if !status.is_success() {
			bail!("sleep actor failed with {status}: {body}");
		}
		Ok(())
	}

	async fn wait_envoy(&self) -> Result<()> {
		let deadline = Instant::now() + Duration::from_secs(60);
		while Instant::now() < deadline {
			if let Ok(response) = self
				.http
				.get(format!("{}/envoys", self.endpoint))
				.query(&[("namespace", NAMESPACE), ("name", POOL), ("limit", "1")])
				.bearer_auth(TOKEN)
				.send()
				.await
			{
				let body = response.text().await.unwrap_or_default();
				if body.contains("pool_name") {
					return Ok(());
				}
			}
			sleep(Duration::from_millis(250)).await;
		}
		bail!("timed out waiting for envoy registration")
	}

}

/// Unit actions take no positional args; every other action takes exactly one.
fn action_body(args: Value) -> String {
	match args {
		Value::Array(_) => json!({"args": []}).to_string(),
		other => json!({"args": [other]}).to_string(),
	}
}

fn percentiles(values: &mut [f64]) -> (f64, f64, f64, f64) {
	values.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
	let mean = values.iter().sum::<f64>() / values.len() as f64;
	let at = |q: f64| {
		let index = ((values.len() as f64 - 1.0) * q).round() as usize;
		values[index.min(values.len() - 1)]
	};
	(mean, at(0.50), at(0.95), at(0.99))
}

async fn rss_kb(pid: u32) -> Result<u64> {
	let statm = std::fs::read_to_string(format!("/proc/{pid}/statm"))?;
	let resident_pages: u64 = statm
		.split_whitespace()
		.nth(1)
		.context("statm resident field")?
		.parse()?;
	Ok(resident_pages * 4)
}

fn pid_of(pidfile: &str) -> Result<u32> {
	let raw = std::fs::read_to_string(pidfile)?;
	raw.trim().parse().context("parse pidfile")
}

fn engine_pid(engine_pidfile: &str) -> Result<u32> {
	pid_of(engine_pidfile)
}

fn run_prefix() -> String {
	arg("--prefix").unwrap_or_else(|| {
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_secs().to_string())
			.unwrap_or_else(|_| "run".to_owned())
	})
}

fn arg(name: &str) -> Option<String> {
	let args: Vec<String> = std::env::args().collect();
	let index = args.iter().position(|arg| arg == name)?;
	args.get(index + 1).cloned()
}

async fn wait_sleeping(client: &Client, actor_id: &str) -> Result<()> {
	let deadline = Instant::now() + Duration::from_secs(30);
	while Instant::now() < deadline {
		if client.is_sleeping(actor_id).await.unwrap_or(false) {
			return Ok(());
		}
		sleep(Duration::from_millis(20)).await;
	}
	bail!("actor {actor_id} never went to sleep")
}

// ------------------------------------------------------------------ cold start

async fn cold_start(client: &Client, trials: usize, actor_name: &str) -> Result<()> {
	let prefix = run_prefix();
	let mut samples = Vec::with_capacity(trials);
	for trial in 0..trials {
		let actor_id = client.create_actor(actor_name, &format!("{prefix}-cold-{trial}")).await?;
		// Warm the actor once so its state exists, then let it sleep.
		let args = if actor_name == "benchdb" {
			json!([])
		} else {
			json!({"amount": 1})
		};
		let action = if actor_name == "benchdb" { "countRows" } else { "touch" };
		client.action(&actor_id, action, args).await?;
		client.sleep_actor(&actor_id).await?;
		wait_sleeping(client, &actor_id).await?;
		sleep(Duration::from_millis(50)).await;

		let wake_args = if actor_name == "benchdb" {
			json!([])
		} else {
			json!({"amount": 1})
		};
		let elapsed = client.action_time(&actor_id, action, wake_args).await?;
		samples.push(elapsed.as_secs_f64() * 1000.0);

		if trial % 10 == 0 {
			eprintln!("  trial {trial}: {:.3} ms", samples[trial]);
		}
	}

	let (mean, p50, p95, p99) = percentiles(&mut samples);
	println!("COLDSTART actor={actor_name} trials={trials}");
	println!("  mean_ms={mean:.3} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3}");
	println!("  samples_ms={}", serde_json::to_string(&samples)?);
	Ok(())
}

// ---------------------------------------------------------------------- memory

async fn memory(client: &Client, counts: &[usize]) -> Result<()> {
	let prefix = run_prefix();
	let runner_pid = pid_of("/root/rivet-rivete2e/bench-e2e/run/runner.pid")?;
	let engine_pid = engine_pid("/root/rivet-rivete2e/bench-e2e/run/engine.pid")?;
	println!("MEMORY (KB, RSS)");
	println!("  n,runner_rss_hot_kb,engine_rss_hot_kb,runner_rss_settled_kb,engine_rss_settled_kb");
	for &count in counts {
		let started = Instant::now();
		for i in 0..count {
			client
				.create_actor("idle", &format!("{prefix}-mem-{count}-{i}"))
				.await
				.with_context(|| format!("create actor {i}/{count}"))?;
		}
		let create_elapsed = started.elapsed();
		// Sample with the freshly created actors still hot (they auto-sleep after going idle).
		let runner_hot = rss_kb(runner_pid).await?;
		let engine_hot = rss_kb(engine_pid).await?;
		sleep(Duration::from_secs(3)).await;
		let runner_rss = rss_kb(runner_pid).await?;
		let engine_rss = rss_kb(engine_pid).await?;
		println!(
			"  {count},{runner_hot},{engine_hot},{runner_rss},{engine_rss} # create={:.1}s",
			create_elapsed.as_secs_f64()
		);
	}
	Ok(())
}


// ------------------------------------------------------------------ prom scrape

const METRIC_PREFIXES: &[&str] = &[
	"udb_operation_bytes",
	"udb_operation_keys",
	"udb_operation_total",
	"udb_transaction_total",
	"sqlite_commit",
	"sqlite_pump",
	"sqlite_compaction",
	"sqlite_get_pages",
	"sqlite_shard_cache",
	"sqlite_branch",
	"pegboard_envoy_ws_message",
	"guard_route_phase",
	"depot_",
];

/// Scrapes the engine's shared Prometheus endpoint into a flat series map.
async fn scrape_metrics(metrics_port: u16) -> Result<BTreeMap<String, f64>> {
	let http = reqwest::Client::new();
	let body = http
		.get(format!("http://127.0.0.1:{metrics_port}/metrics"))
		.send()
		.await?
		.text()
		.await?;
	let mut series = BTreeMap::new();
	for line in body.lines() {
		if line.starts_with('#') || line.trim().is_empty() {
			continue;
		}
		let Some((key, value)) = line.rsplit_once(' ') else {
			continue;
		};
		let Ok(value) = value.trim().parse::<f64>() else {
			continue;
		};
		if !METRIC_PREFIXES.iter().any(|prefix| key.starts_with(prefix)) {
			continue;
		}
		*series.entry(key.to_owned()).or_insert(0.0) += value;
	}
	Ok(series)
}

fn print_deltas(label: &str, before: &BTreeMap<String, f64>, after: &BTreeMap<String, f64>) {
	println!("STATS {label}");
	let mut keys: Vec<&String> = after.keys().collect();
	for key in before.keys() {
		if !after.contains_key(key) {
			keys.push(key);
		}
	}
	for key in keys {
		let now = after.get(key).copied().unwrap_or(0.0);
		let then = before.get(key).copied().unwrap_or(0.0);
		let delta = now - then;
		if delta.abs() > f64::EPSILON {
			println!("  {key} {delta}");
		}
	}
}

async fn stats_commit(client: &Client, rows: u32, reps: usize, metrics_port: u16) -> Result<()> {
	let prefix = run_prefix();
	let actor_id = client.create_actor("benchdb", &format!("{prefix}-stats-{rows}")).await?;
	client.action(&actor_id, "insertRows", json!({"rows": 1})).await?;
	sleep(Duration::from_millis(500)).await;

	let db_bytes_before = dir_bytes("/root/rivet-rivete2e/bench-e2e/run/db")?;
	let before = scrape_metrics(metrics_port).await?;
	let started = Instant::now();
	for _ in 0..reps {
		client
			.action(&actor_id, "insertRows", json!({"rows": rows}))
			.await?;
	}
	let elapsed = started.elapsed();
	let after = scrape_metrics(metrics_port).await?;
	let db_bytes_after = dir_bytes("/root/rivet-rivete2e/bench-e2e/run/db")?;
	print_deltas(&format!("commit rows={rows} reps={reps}"), &before, &after);
	println!(
		"  client_total_ms={:.3} client_per_commit_ms={:.3} rocksdb_dir_growth_bytes={}",
		elapsed.as_secs_f64() * 1000.0,
		elapsed.as_secs_f64() * 1000.0 / reps as f64,
		db_bytes_after.saturating_sub(db_bytes_before)
	);
	Ok(())
}

async fn stats_wake(client: &Client, trials: usize, actor_name: &str, metrics_port: u16) -> Result<()> {
	let prefix = run_prefix();
	let mut actors = Vec::with_capacity(trials);
	for trial in 0..trials {
		let actor_id = client
			.create_actor(actor_name, &format!("{prefix}-wake-{trial}"))
			.await?;
		let warm_args = if actor_name == "benchdb" { json!([]) } else { json!({"amount": 1}) };
		let warm_action = if actor_name == "benchdb" { "countRows" } else { "touch" };
		client.action(&actor_id, warm_action, warm_args).await?;
		client.sleep_actor(&actor_id).await?;
		wait_sleeping(client, &actor_id).await?;
		actors.push(actor_id);
	}
	sleep(Duration::from_secs(1)).await;

	let before = scrape_metrics(metrics_port).await?;
	let mut samples = Vec::with_capacity(trials);
	for actor_id in &actors {
		let args = if actor_name == "benchdb" { json!([]) } else { json!({"amount": 1}) };
		let action = if actor_name == "benchdb" { "countRows" } else { "touch" };
		samples.push(client.action_time(actor_id, action, args).await?.as_secs_f64() * 1000.0);
	}
	let after = scrape_metrics(metrics_port).await?;
	let (mean, p50, p95, p99) = percentiles(&mut samples);
	print_deltas(&format!("wake actor={actor_name} trials={trials}"), &before, &after);
	println!("  wake mean_ms={mean:.3} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3}");
	Ok(())
}

fn dir_bytes(path: &str) -> Result<u64> {
	let mut total = 0;
	let mut stack = vec![std::path::PathBuf::from(path)];
	while let Some(dir) = stack.pop() {
		let Ok(entries) = std::fs::read_dir(&dir) else {
			continue;
		};
		for entry in entries.flatten() {
			let Ok(metadata) = entry.metadata() else {
				continue;
			};
			if metadata.is_dir() {
				stack.push(entry.path());
			} else {
				total += metadata.len();
			}
		}
	}
	Ok(total)
}

// --------------------------------------------------------------------- commits

async fn commits(client: &Client, rows: &[u32], reps: usize) -> Result<()> {
	let prefix = run_prefix();
	println!("COMMITS");
	println!("  rows,rep,client_ms");
	for &row_count in rows {
		let actor_id = client.create_actor("benchdb", &format!("{prefix}-commit-{row_count}")).await?;
		client.action(&actor_id, "insertRows", json!({"rows": 0})).await?;
		for rep in 0..reps {
			let started = Instant::now();
			let body = client
				.action(&actor_id, "insertRows", json!({"rows": row_count}))
				.await?;
			let elapsed = started.elapsed().as_secs_f64() * 1000.0;
			println!("  {row_count},{rep},{elapsed:.3} # rows_now={body}");
		}
	}
	Ok(())
}

// ------------------------------------------------------------------------ probe

async fn probe(client: &Client) -> Result<()> {
	client.create_namespace().await?;
	println!("envoys: {}", tokio_text(client, "/envoys?namespace=default&name=default&limit=5").await?);
	println!("actors: {}", tokio_text(client, "/actors?namespace=default&limit=5").await?);
	Ok(())
}

async fn tokio_text(client: &Client, path: &str) -> Result<String> {
	let response = client
		.http
		.get(format!("{}{path}", client.endpoint))
		.bearer_auth(TOKEN)
		.send()
		.await?;
		Ok(response.text().await?)
}

// ------------------------------------------------------------------------ spawn

/// Starts a runner process (bench-runner) pointed at the engine, writes its pidfile.
async fn spawn_runner() -> Result<()> {
	let binary = "/root/rivet-rivete2e/bench-e2e/run/bench-runner";
	let endpoint = arg("--endpoint").unwrap_or_else(|| "http://127.0.0.1:6420".to_owned());
	let child = Command::new(binary)
		.env("RIVET_ENDPOINT", &endpoint)
		.env("RIVET_TOKEN", TOKEN)
		.env("RIVET_NAMESPACE", NAMESPACE)
		.env("RIVET_POOL_NAME", POOL)
		.env("RIVETKIT_ENGINE_SPAWN", "never")
		.env("RUST_LOG", "info")
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.spawn()
		.context("spawn bench-runner")?;
	let pid = child.id().context("bench-runner pid")?;
	std::fs::write("/root/rivet-rivete2e/bench-e2e/run/runner.pid", pid.to_string())?;
	println!("runner pid {pid}");
	// Keep it alive for the duration of the harness process by leaking the child handle.
	std::mem::forget(child);
	Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
	let mode = std::env::args().nth(1).unwrap_or_else(|| "probe".to_owned());
	let endpoint = arg("--endpoint").unwrap_or_else(|| "http://127.0.0.1:6420".to_owned());
	let client = Client::new(endpoint.clone());

	match mode.as_str() {
		"probe" => probe(&client).await,
		"coldstart" => {
			client.create_namespace().await?;
			let trials = arg("--trials")
				.map(|value| value.parse().expect("trials"))
				.unwrap_or(50);
			let actor = arg("--actor").unwrap_or_else(|| "bench".to_owned());
			cold_start(&client, trials, &actor).await
		}
		"memory" => {
			client.create_namespace().await?;
			let counts: Vec<usize> = arg("--counts")
				.map(|value| {
					value
						.split(',')
						.map(|part| part.parse().expect("count"))
						.collect()
				})
				.unwrap_or_else(|| vec![1, 100, 1000, 5000]);
			memory(&client, &counts).await
		}
		"commits" => {
			client.create_namespace().await?;
			let rows: Vec<u32> = arg("--rows")
				.map(|value| {
					value
						.split(',')
						.map(|part| part.parse().expect("rows"))
						.collect()
				})
				.unwrap_or_else(|| vec![1, 10, 100]);
			let reps = arg("--reps")
				.map(|value| value.parse().expect("reps"))
				.unwrap_or(10);
			commits(&client, &rows, reps).await
		}
		"stats-commit" => {
			client.create_namespace().await?;
			let rows = arg("--rows")
				.map(|value| value.parse().expect("rows"))
				.unwrap_or(100);
			let reps = arg("--reps")
				.map(|value| value.parse().expect("reps"))
				.unwrap_or(10);
			let metrics_port = arg("--metrics-port")
				.map(|value| value.parse().expect("metrics port"))
				.unwrap_or(6430);
			stats_commit(&client, rows, reps, metrics_port).await
		}
		"stats-wake" => {
			client.create_namespace().await?;
			let trials = arg("--trials")
				.map(|value| value.parse().expect("trials"))
				.unwrap_or(20);
			let actor = arg("--actor").unwrap_or_else(|| "benchdb".to_owned());
			let metrics_port = arg("--metrics-port")
				.map(|value| value.parse().expect("metrics port"))
				.unwrap_or(6430);
			stats_wake(&client, trials, &actor, metrics_port).await
		}
		"spawn-runner" => spawn_runner().await,
		"wait-envoy" => {
			client.wait_envoy().await?;
			println!("envoy ready");
			Ok(())
		}
		other => bail!("unknown mode `{other}`"),
	}
}

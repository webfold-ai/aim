//! Workload arguments and results, shared by the seven workloads.

use std::path::PathBuf;

use anyhow::Result;

use crate::{backend::Backend, json::Json, stats::Stats};

pub mod concurrency;
pub mod depot;
pub mod kv;

/// Page payload shape. Both are synthetic and each is labelled in the cell it appears in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payload {
	/// Incompressible bytes: lz4 finds almost no repeats, so this column measures the store rather
	/// than the compressor.
	Random,
	/// A SQLite-shaped page: a file header, then records of small integers and repeated text, which
	/// is what an ordinary table page looks like and what lz4 actually shrinks in production.
	Compressible,
}

impl Payload {
	pub fn parse(name: &str) -> Result<Self> {
		match name {
			"random" => Ok(Payload::Random),
			"compressible" => Ok(Payload::Compressible),
			other => anyhow::bail!("unknown payload {other:?}; expected random or compressible"),
		}
	}

	pub fn label(self) -> &'static str {
		match self {
			Payload::Random => "SYNTHETIC-RANDOM",
			Payload::Compressible => "SYNTHETIC-COMPRESSIBLE",
		}
	}
}

/// One correctness check, reported beside the speed numbers it qualifies.
#[derive(Clone, Debug)]
pub struct Check {
	pub name: String,
	pub passed: bool,
	pub detail: String,
}

/// Everything one process launch needs to run one cell.
#[derive(Clone, Debug)]
pub struct CellArgs {
	pub backend: Backend,
	pub dataset_keys: u64,
	/// Operations per observation: reads per pass, commits per pass, commits per task.
	pub ops: usize,
	pub reps: usize,
	/// Keys returned by one range scan.
	pub scan_keys: usize,
	pub reverse: bool,
	/// Concurrent tasks, for the contended workload.
	pub tasks: usize,
	/// Keys per commit (1 or 10), commits in the depot read history, or hot counters.
	pub width: usize,
	/// Dirty pages in a depot commit.
	pub pages: u32,
	pub payload: Payload,
	pub pg_url: Option<String>,
	pub data_dir: PathBuf,
}

/// What a workload reports: one primary metric, any secondary metrics, the facts that make the
/// number interpretable, and the correctness checks.
#[derive(Debug)]
pub struct CellResult {
	pub primary_name: String,
	pub primary: Stats,
	pub extras: Vec<(String, Stats)>,
	pub facts: Vec<(String, Json)>,
	pub checks: Vec<Check>,
	pub cold: Option<f64>,
}

impl CellResult {
	pub fn new(primary_name: &str, primary: Stats) -> Self {
		let cold = primary.samples.first().copied();
		CellResult {
			primary_name: primary_name.to_string(),
			primary,
			extras: Vec::new(),
			facts: Vec::new(),
			checks: Vec::new(),
			cold,
		}
	}

	pub fn extra(mut self, name: &str, stats: Stats) -> Self {
		self.extras.push((name.to_string(), stats));
		self
	}

	pub fn fact(mut self, name: &str, value: Json) -> Self {
		self.facts.push((name.to_string(), value));
		self
	}

	pub fn check(mut self, name: &str, passed: bool, detail: impl Into<String>) -> Self {
		self.checks.push(Check {
			name: name.to_string(),
			passed,
			detail: detail.into(),
		});
		self
	}

	/// Every check passed.
	pub fn all_checks_passed(&self) -> bool {
		self.checks.iter().all(|check| check.passed)
	}
}

/// xorshift64*, so a run is reproducible from its seed and the sequence does not depend on the
/// machine or the standard library's RNG.
pub struct Rng(u64);

impl Rng {
	pub fn new(seed: u64) -> Self {
		Rng(seed | 1)
	}

	pub fn next_u64(&mut self) -> u64 {
		let mut x = self.0;
		x ^= x >> 12;
		x ^= x << 25;
		x ^= x >> 27;
		self.0 = x;
		x.wrapping_mul(0x2545_f491_4f6c_dd1d)
	}

	/// Uniform-enough index below `bound`. The modulo bias at these bounds is orders of magnitude
	/// below the measurement noise.
	pub fn below(&mut self, bound: u64) -> u64 {
		if bound == 0 {
			0
		} else {
			self.next_u64() % bound
		}
	}
}

/// A 32-byte key whose lexicographic order is its index order, so a range scan over the dataset is
/// a scan over the index and a reverse scan walks it backwards.
pub fn kv_key(index: u64) -> Vec<u8> {
	let mut key = Vec::with_capacity(32);
	key.push(0x02);
	key.extend_from_slice(&[0u8; 23]);
	key.extend_from_slice(&index.to_be_bytes());
	key
}

/// A 100-byte value, distinct per index, so a read that returns another key's value is visible.
pub fn kv_value(index: u64) -> Vec<u8> {
	let mut value = Vec::with_capacity(100);
	value.extend_from_slice(b"udb-bench-value:");
	value.extend_from_slice(&index.to_be_bytes());
	while value.len() < 100 {
		value.push(b'.');
	}
	value.truncate(100);
	value
}

/// Reads one key in its own transaction.
pub async fn read_key(db: &universaldb::Database, key: &[u8]) -> Result<Option<Vec<u8>>> {
	use universaldb::utils::IsolationLevel::Serializable;

	let key = key.to_vec();
	let value = db
		.txn("udb_bench_read_key", move |tx| {
			let key = key.clone();
			async move { Ok(tx.informal().get(&key, Serializable).await?.map(|v| v.to_vec())) }
		})
		.await?;
	Ok(value)
}

pub fn optional_int(value: Option<u64>) -> Json {
	Json::opt_int(value.map(|value| value as i64))
}
//! Results in the sangdb-bench JSON schema.
//!
//! The schema is the one `sangdb-bench/results/*/*.json` already uses
//! (`schema_version: 1`): a `manifest`, a `scenario`, a `summary` of percentiles,
//! and a `competing_log`. A chaos run has more than one number to report, so a
//! run may add a `chaos` object alongside them; the base fields keep their
//! meaning, and `summary` carries the latency percentiles of that run.
//!
//! `serde_json` appears here and nowhere else in the crate: emitting the schema
//! is the one unavoidable case.

use std::{
	collections::BTreeMap,
	path::Path,
	process::Command,
};

use anyhow::{Context, Result};
use serde::Serialize;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct Manifest {
	pub host: String,
	pub os: String,
	pub arch: String,
	pub cpu_count: usize,
	pub mem_bytes: u64,
	pub rustc_version: String,
	pub crate_versions: BTreeMap<String, String>,
	pub start_iso: String,
	/// What produced the numbers: the surface under test.
	pub surface: String,
	pub commit: Option<String>,
	pub build_profile: String,
	pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Scenario {
	pub name: String,
	pub n: u64,
	pub warmup_ms: u64,
	pub measurement_ms: u64,
	pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
	/// `"time"` for every run in this crate.
	pub kind: String,
	pub unit: String,
	pub min: f64,
	pub mean: f64,
	pub median: f64,
	pub p95: f64,
	pub p99: f64,
	pub stddev: f64,
	pub n: u64,
	pub crdt_property_held: Option<bool>,
}

impl Summary {
	/// `values` must be sorted ascending.
	pub fn from_sorted(values: &[f64], unit: &str) -> Option<Self> {
		if values.is_empty() {
			return None;
		}
		let n = values.len() as f64;
		let mean = values.iter().sum::<f64>() / n;
		let variance =
			values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n.max(1.0);
		Some(Self {
			kind: "time".into(),
			unit: unit.into(),
			min: values[0],
			mean,
			median: percentile(values, 0.50),
			p95: percentile(values, 0.95),
			p99: percentile(values, 0.99),
			stddev: variance.sqrt(),
			n: values.len() as u64,
			crdt_property_held: None,
		})
	}
}

/// Nearest-rank percentile over a sorted slice.
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
	if sorted.is_empty() {
		return 0.0;
	}
	let rank = (q * sorted.len() as f64).ceil().max(1.0) as usize;
	sorted[rank.min(sorted.len()) - 1]
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
	pub manifest: Manifest,
	pub scenario: Scenario,
	pub summary: Option<Summary>,
	/// Free-form run-specific detail: the invariants, the toxic settings, the
	/// crash phases. Optional so a plain timing run matches the base schema
	/// exactly.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub chaos: Option<serde_json::Value>,
	pub competing_log: Option<serde_json::Value>,
	pub schema_version: u32,
}

impl Report {
	pub fn write(&self, path: &Path) -> Result<()> {
		if let Some(parent) = path.parent() {
			std::fs::create_dir_all(parent)
				.with_context(|| format!("creating results dir {}", parent.display()))?;
		}
		let json = serde_json::to_string_pretty(self).context("serializing report")?;
		std::fs::write(path, format!("{json}\n"))
			.with_context(|| format!("writing report {}", path.display()))?;
		Ok(())
	}
}

/// Everything a measurement has to declare alongside the number.
pub fn manifest(surface: &str, build_profile: &str, crate_versions: BTreeMap<String, String>) -> Manifest {
	Manifest {
		host: std::env::var("HOSTNAME").unwrap_or_else(|_| "unknown".into()),
		os: std::env::consts::OS.into(),
		arch: std::env::consts::ARCH.into(),
		cpu_count: std::thread::available_parallelism()
			.map(|n| n.get())
			.unwrap_or(0),
		mem_bytes: 0,
		rustc_version: command_output("rustc", &["-V"])
			.unwrap_or_else(|| "unknown (rustc not on PATH)".into()),
		crate_versions,
		start_iso: iso_now(),
		surface: surface.into(),
		commit: command_output("git", &["rev-parse", "HEAD"]),
		build_profile: build_profile.into(),
		notes: None,
	}
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
	let output = Command::new(program).args(args).output().ok()?;
	if !output.status.success() {
		return None;
	}
	let text = String::from_utf8(output.stdout).ok()?;
	let text = text.trim().to_string();
	if text.is_empty() { None } else { Some(text) }
}

/// Seconds since the epoch, ISO 8601. No date-time crate for one field.
pub fn iso_now() -> String {
	let secs = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_secs())
		.unwrap_or(0);
	let (year, month, day, hour, minute, second) = civil_from_unix(secs);
	format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's days-from-civil inverse: unix seconds to a UTC breakdown.
fn civil_from_unix(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
	let days = (secs / 86_400) as i64;
	let rem = secs % 86_400;

	let z = days + 719_468;
	let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
	let doe = z - era * 146_097;
	let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
	let y = yoe + era * 400;
	let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
	let mp = (5 * doy + 2) / 153;
	let d = doy - (153 * mp + 2) / 5 + 1;
	let m = if mp < 10 { mp + 3 } else { mp - 9 };
	let y = if m <= 2 { y + 1 } else { y };

	(
		y,
		m as u32,
		d as u32,
		(rem / 3600) as u32,
		((rem % 3600) / 60) as u32,
		(rem % 60) as u32,
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn percentiles_are_nearest_rank() {
		let values: Vec<f64> = (1..=100).map(f64::from).collect();
		assert_eq!(percentile(&values, 0.50), 50.0);
		assert_eq!(percentile(&values, 0.99), 99.0);
		assert_eq!(percentile(&values, 1.0), 100.0);
	}

	#[test]
	fn civil_conversion_matches_known_instants() {
		// 1970-01-01T00:00:00Z
		assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
		// 2026-09-28T00:00:00Z
		assert_eq!(
			civil_from_unix(1_790_553_600),
			(2026, 9, 28, 0, 0, 0)
		);
		// 2026-10-04T15:27:00Z
		assert_eq!(
			civil_from_unix(1_791_127_620),
			(2026, 10, 4, 15, 27, 0)
		);
	}
}
//! Machine manifest.
//!
//! Every number this harness emits carries the machine it was measured on. A speed figure without
//! the host, the core count, the governor and the build profile is not a measurement, it is an
//! anecdote, so the manifest is filled from the running machine at report time rather than passed
//! in by hand.

use std::{process::Command, time::SystemTime};

use crate::json::Json;

/// Shell out for a single trimmed line, or `None` when the tool is unavailable.
fn probe(program: &str, args: &[&str]) -> Option<String> {
	let output = Command::new(program).args(args).output().ok()?;
	if !output.status.success() {
		return None;
	}
	let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
	if text.is_empty() { None } else { Some(text) }
}

/// Read the first line of a file, if it exists and is readable.
fn first_line(path: &str) -> Option<String> {
	let text = std::fs::read_to_string(path).ok()?;
	text.lines().next().map(|line| line.trim().to_string())
}

/// Number of CPUs the kernel reports, which is what a workload is actually scheduled against.
fn cpu_count() -> Option<u64> {
	std::thread::available_parallelism()
		.ok()
		.map(|n| n.get() as u64)
}

/// Scaling governor of CPU 0, or `null` when the platform exposes none (a VM or a box with the
/// intel_pstate driver detached). `null` here means "not exposed", not "performance".
fn governor() -> Option<String> {
	first_line("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
}

pub fn build(backend: &str, date: &str) -> Json {
	let commit = probe("git", &["rev-parse", "HEAD"]);
	let short_commit = commit
		.as_ref()
		.map(|hash| hash.chars().take(12).collect::<String>());
	let rustc_version = probe("rustc", &["-V"]);
	let host = first_line("/proc/sys/kernel/hostname").or_else(|| probe("uname", &["-n"]));
	let cpu_model = std::fs::read_to_string("/proc/cpuinfo")
		.ok()
		.and_then(|text| {
			text.lines()
				.find(|line| line.starts_with("model name"))
				.and_then(|line| line.split(':').nth(1))
				.map(|value| value.trim().to_string())
		});

	let start_iso = chrono::Utc::now().to_rfc3339();
	let _ = SystemTime::now();

	Json::Obj(vec![
		("host".into(), Json::opt_str(host)),
		("os".into(), Json::str("Linux")),
		("arch".into(), Json::str(std::env::consts::ARCH)),
		("cpu_model".into(), Json::opt_str(cpu_model)),
		(
			"cpu_count".into(),
			cpu_count().map(|count| Json::Int(count as i64)).unwrap_or(Json::Null),
		),
		("cpu_governor".into(), Json::opt_str(governor())),
		("rustc_version".into(), Json::opt_str(rustc_version)),
		("commit".into(), Json::opt_str(short_commit)),
		(
			"profile".into(),
			// A debug build is labelled DEBUG everywhere it appears, and is never compared against
			// a release number or against a published claim.
			Json::str(if cfg!(debug_assertions) { "DEBUG" } else { "release" }),
		),
		// Link-time optimisation and codegen-unit count change the machine code materially, so
		// they are baked in from the build rather than left to the reader's memory. They are
		// captured with `option_env!` because cargo exposes the profile overrides as environment
		// variables at build time.
		(
			"lto".into(),
			Json::opt_str(option_env!("CARGO_PROFILE_RELEASE_LTO").map(str::to_string)),
		),
		(
			"codegen_units".into(),
			Json::opt_str(
				option_env!("CARGO_PROFILE_RELEASE_CODEGEN_UNITS").map(str::to_string),
			),
		),
		(
			"opt_level".into(),
			Json::opt_str(option_env!("CARGO_PROFILE_RELEASE_OPT_LEVEL").map(str::to_string)),
		),
		("backend".into(), Json::str(backend)),
		("date".into(), Json::str(date)),
		("start_iso".into(), Json::str(start_iso)),
		("data_synthetic".into(), Json::Bool(true)),
	])
}
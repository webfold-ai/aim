//! Process-level measurements that the store itself does not report.

use std::path::Path;

/// Peak resident set size of this process (`VmHWM`), in bytes.
///
/// The kernel's own high-water mark, not a sampled RSS: it cannot miss a spike between samples.
pub fn vm_hwm_bytes() -> Option<u64> {
	status_kib("VmHWM:")
}

/// Current resident set size (`VmRSS`), in bytes.
pub fn vm_rss_bytes() -> Option<u64> {
	status_kib("VmRSS:")
}

fn status_kib(prefix: &str) -> Option<u64> {
	let status = std::fs::read_to_string("/proc/self/status").ok()?;
	let line = status
		.lines()
		.find(|line| line.starts_with(prefix))
		.or_else(|| {
			// `VmHWM:` and `VmRSS:` both appear with the colon attached on Linux; fall back to a
			// prefix match without it rather than returning nothing on a variant that differs.
			status.lines().find(|line| line.starts_with(prefix.trim_end_matches(':')))
		})?;
	let kib: u64 = line
		.split_whitespace()
		.nth(1)
		.and_then(|value| value.parse().ok())?;
	Some(kib * 1024)
}

/// CPU time consumed by this process across all threads, in seconds: `(utime + stime)`.
///
/// Reported against wall time so a parallel number that burns cores is visible as such rather than
/// passing as a free win.
pub fn cpu_seconds() -> Option<f64> {
	let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
	// The comm field is parenthesised and may contain spaces, so fields are counted after it.
	let rest = stat.rsplit_once(") ")?.1;
	let fields: Vec<&str> = rest.split_whitespace().collect();
	// Fields after comm: state is index 0, so utime is index 11 and stime index 12.
	let utime: f64 = fields.get(11)?.parse().ok()?;
	let stime: f64 = fields.get(12)?.parse().ok()?;
	let ticks_per_second = 100.0;
	Some((utime + stime) / ticks_per_second)
}

/// Total size of the files under `path`, following no symlinks.
pub fn dir_bytes(path: &Path) -> Option<u64> {
	let mut total = 0u64;
	let mut stack = vec![path.to_path_buf()];
	while let Some(dir) = stack.pop() {
		let entries = std::fs::read_dir(&dir).ok()?;
		for entry in entries.flatten() {
			let meta = match entry.metadata() {
				Ok(meta) => meta,
				Err(_) => continue,
			};
			if meta.is_dir() {
				stack.push(entry.path());
			} else {
				total += meta.len();
			}
		}
	}
	Some(total)
}

/// Size of a Postgres database in bytes, or `None` when there is no server to ask.
pub async fn postgres_database_bytes(connection_string: Option<&str>) -> Option<u64> {
	let connection_string = connection_string?;
	let mut config = connection_string
		.parse::<tokio_postgres::Config>()
		.ok()?;
	config.connect_timeout(std::time::Duration::from_secs(2));
	let (client, connection) = config.connect(tokio_postgres::NoTls).await.ok()?;
	tokio::spawn(async move {
		let _ = connection.await;
	});
	let row = client
		.query_one("SELECT pg_database_size(current_database())", &[])
		.await
		.ok()?;
	row.try_get::<_, i64>(0).ok().map(|bytes| bytes as u64)
}
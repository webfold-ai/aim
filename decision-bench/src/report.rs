//! Three-column report writer.

use crate::schema::{Report, ScoredRow};
use std::io::Write;

/// Write a `ScoredRow` NDJSON stream to `w`. One row per line.
pub fn write_scored_ndjson<W: Write>(w: &mut W, rows: &[ScoredRow]) -> std::io::Result<()> {
    for row in rows {
        let line = serde_json::to_string(row).expect("ScoredRow is always serializable");
        writeln!(w, "{}", line)?;
    }
    Ok(())
}

/// Compute the aggregate report from scored rows.
pub fn aggregate(
    backend: &str,
    split: &str,
    split_sha256: &str,
    rows: &[ScoredRow],
    output_blake3: &str,
    baseline_backend: &str,
    baseline_exact_match_accuracy: f64,
) -> Report {
    let n = rows.len();
    let em_sum = rows.iter().filter(|r| r.exact_match).count() as f64;
    let f1_sum: f64 = rows
        .iter()
        .map(|r| {
            let (_, _, f1) = crate::judge::set_f1(&r.predicted, &r.gold);
            f1
        })
        .sum();
    let mut latencies: Vec<u64> = rows.iter().map(|r| r.latency_us).collect();
    latencies.sort_unstable();

    let em_acc = if n == 0 { 0.0 } else { em_sum / n as f64 };
    let mean_f1 = if n == 0 { 0.0 } else { f1_sum / n as f64 };
    let mean_us = if n == 0 {
        0.0
    } else {
        latencies.iter().sum::<u64>() as f64 / n as f64
    };
    let p50 = crate::judge::percentile(&latencies, 0.50);
    let p95 = crate::judge::percentile(&latencies, 0.95);
    let delta_pp = (em_acc - baseline_exact_match_accuracy) * 100.0;

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let generated_at = unix_to_iso8601(now);

    Report {
        backend: backend.to_string(),
        split: split.to_string(),
        split_sha256: split_sha256.to_string(),
        exact_match_accuracy: em_acc,
        set_f1: mean_f1,
        n,
        mean_latency_us: mean_us,
        p50_latency_us: p50,
        p95_latency_us: p95,
        baseline_backend: baseline_backend.to_string(),
        baseline_exact_match_accuracy,
        delta_vs_baseline_pp: delta_pp,
        output_blake3: output_blake3.to_string(),
        generated_at,
    }
}

/// Minimal ISO 8601 (UTC) formatter — avoids pulling in `chrono`.
fn unix_to_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let mut year = 1970i64;
    let mut remaining_days = days;
    loop {
        let leap = is_leap(year);
        let year_days = if leap { 366 } else { 365 };
        if remaining_days < year_days {
            break;
        }
        remaining_days -= year_days;
        year += 1;
    }
    let leap = is_leap(year);
    let month_days = if leap {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    let mut month = 1u32;
    for &d in &month_days {
        if remaining_days < d {
            break;
        }
        remaining_days -= d;
        month += 1;
    }
    let day = remaining_days + 1;
    let secs_today = secs % 86_400;
    let hour = secs_today / 3600;
    let minute = (secs_today % 3600) / 60;
    let second = secs_today % 60;
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z",
        year = year,
        month = month,
        day = day as i64,
        hour = hour,
        minute = minute,
        second = second,
    )
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

/// BLAKE3 over a byte slice — pure-Rust via the `blake3` crate.
pub fn blake3_hex(bytes: &[u8]) -> String {
    let hash = blake3::hash(bytes);
    hash.to_hex().to_string()
}

/// BLAKE3 hex of the on-disk scored NDJSON, for regression-gate locking.
pub fn sha256_hex(bytes: &[u8]) -> String {
    // We use BLAKE3 for split content addressing too — same primitive,
    // same trust. (The field name is `split_sha256` for backwards
    // compatibility with the schema; the value is BLAKE3.)
    blake3_hex(bytes)
}

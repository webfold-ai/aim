//! Row schema for decision splits + scored output.
//!
//! Single-label rows: `{"text": ..., "class": N, "labels": ["name"]}`
//! Multi-label rows:  `{"text": ..., "labels": ["a", "b"]}`
//!
//! The `class` field is optional — when present it is an integer class
//! index that the scorer can compare against the predicted class. When
//! absent, scoring falls back to label-set equality.

use serde::{Deserialize, Serialize};

/// One row of an input split.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Row {
    /// The decision input (text, JSON blob, anything string-shaped).
    pub text: String,
    /// Optional integer class index (closed-form scoring fast-path).
    #[serde(default)]
    pub class: Option<i64>,
    /// Label set — the gold standard for multi-label tasks, or the
    /// human-readable projection of `class` for single-label tasks.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Optional split identifier for batched NDJSON.
    #[serde(default)]
    pub split: Option<String>,
}

/// One row of a backend's scored output.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ScoredRow {
    /// Echoes the input row's text (for joins).
    pub text: String,
    /// Backend's predicted label set.
    pub predicted: Vec<String>,
    /// Gold label set (copied from input for downstream tooling).
    pub gold: Vec<String>,
    /// True iff `predicted` equals `gold` as sets.
    pub exact_match: bool,
    /// Backend's confidence (0..=1) for the prediction, if it emits one.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Latency in microseconds for this row.
    pub latency_us: u64,
}

/// Sidecar JSON: the three-column report.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Report {
    pub backend: String,
    pub split: String,
    pub split_sha256: String,
    /// Quality column. For Fast Decisions: exact-match accuracy.
    pub exact_match_accuracy: f64,
    /// Quality column, softer: set-F1.
    pub set_f1: f64,
    /// Total examples scored.
    pub n: usize,
    /// Speed column: mean latency in microseconds per row.
    pub mean_latency_us: f64,
    /// p50 / p95 latency in microseconds.
    pub p50_latency_us: u64,
    pub p95_latency_us: u64,
    /// Baseline column: name of the floor backend + its quality on the same split.
    pub baseline_backend: String,
    pub baseline_exact_match_accuracy: f64,
    /// "X beats floor by N pp" — explicit three-column statement.
    pub delta_vs_baseline_pp: f64,
    /// BLAKE3 of the scored NDJSON (regression-gate lock).
    pub output_blake3: String,
    /// Wall-clock timestamp (ISO 8601, UTC) of when this report was written.
    pub generated_at: String,
}

impl Report {
    /// Pretty-print as a one-line three-column row, suitable for a markdown
    /// table.
    pub fn to_md_row(&self) -> String {
        format!(
            "| {backend} | {em:.4} | {us:.1} µs | {base}: {base_em:.4} ({delta:+.4}) |",
            backend = self.backend,
            em = self.exact_match_accuracy,
            us = self.mean_latency_us,
            base = self.baseline_backend,
            base_em = self.baseline_exact_match_accuracy,
            delta = self.delta_vs_baseline_pp / 100.0,
        )
    }
}

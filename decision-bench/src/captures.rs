//! Capture NDJSON loader for offline model outputs.
//!
//! A capture file is one JSON object per line:
//!   {"text": ..., "predicted": ["a", "b"], "confidence": 0.97, "latency_us": 1234}
//!
//! Captures are produced by scripts in `captures/` (one-shot, network
//! optional) and consumed by `score_capture`.

use crate::schema::ScoredRow;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CaptureRow {
    pub text: String,
    pub predicted: Vec<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub latency_us: Option<u64>,
}

/// Load a capture NDJSON, joined to a gold split by `text`.
///
/// The split's row order does not have to match the capture's row order
/// — the join is by text. Texts that appear in the split but not the
/// capture (or vice versa) are reported as misses.
pub fn load_capture(path: &Path) -> std::io::Result<Vec<CaptureRow>> {
    let f = File::open(path)?;
    let r = BufReader::new(f);
    let mut out = Vec::new();
    for line in r.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let row: CaptureRow = serde_json::from_str(&line)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        out.push(row);
    }
    Ok(out)
}

/// Join a capture to a gold split by `text`, producing scored rows.
pub fn join_to_scored(
    capture: Vec<CaptureRow>,
    gold: &[crate::schema::Row],
) -> (Vec<ScoredRow>, Vec<String>) {
    let mut by_text: HashMap<&str, &CaptureRow> = HashMap::new();
    for c in &capture {
        by_text.insert(c.text.as_str(), c);
    }
    let mut out = Vec::with_capacity(gold.len());
    let mut misses = Vec::new();
    for g in gold {
        match by_text.get(g.text.as_str()) {
            Some(c) => {
                let em = crate::judge::exact_match(&c.predicted, &g.labels);
                out.push(ScoredRow {
                    text: g.text.clone(),
                    predicted: c.predicted.clone(),
                    gold: g.labels.clone(),
                    exact_match: em,
                    confidence: c.confidence,
                    latency_us: c.latency_us.unwrap_or(0),
                });
            }
            None => misses.push(g.text.clone()),
        }
    }
    (out, misses)
}

/// Load a split NDJSON.
pub fn load_split(path: &Path) -> std::io::Result<Vec<crate::schema::Row>> {
    let f = File::open(path)?;
    let r = BufReader::new(f);
    let mut out = Vec::new();
    for line in r.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let row: crate::schema::Row = serde_json::from_str(&line)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        out.push(row);
    }
    Ok(out)
}

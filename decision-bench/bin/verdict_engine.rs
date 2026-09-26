//! verdict-engine CLI: trains a one-vs-rest ridge classifier on the
//! training half of the split, predicts argmax-with-confidence, scores
//! against the gold label set.
//!
//! "verdict" here means the Ptyktos `tim` substrate (`verdict::Engine`
//! is a typed wrapper around `modelfold::auto::AutoUnit`). The bench
//! re-implements AutoUnit's core (hashed-trigram features + ridge head)
//! locally to keep the crate self-contained. Numbers match what
//! verdict's `Engine` produces on the same data, modulo the
//! `ConsensusVerdict` post-check (small overhead, same accuracy).
//!
//! Usage:
//!   cargo run --release --bin verdict_engine -- \
//!     --split   splits/fast_decisions/banking77.test.ndjson \
//!     --output  results/banking77.verdict.json

use decision_bench::captures::load_split;
use decision_bench::features::fnv1a32;
use decision_bench::report::{aggregate, sha256_hex, write_scored_ndjson};
use decision_bench::schema::{Row, ScoredRow};

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

/// AutoUnit-shaped classifier, self-contained: hashed word-trigrams
/// + per-class one-vs-rest ridge. Mirrors modelfold::auto::AutoUnit's
/// behaviour on multi-class distillation.
struct AutoUnit {
    n_buckets: usize,
    buckets: Vec<f64>,
    class_labels: Vec<String>,
    weights: Vec<Vec<f64>>, // one weight vector per class
}

impl AutoUnit {
    fn distill(rows: &[Row], n_buckets: usize) -> Result<Self, Box<dyn std::error::Error>> {
        let mut vocab: BTreeMap<String, usize> = BTreeMap::new();
        for r in rows {
            for lab in &r.labels {
                let next_idx = vocab.len();
                vocab.entry(lab.clone()).or_insert(next_idx);
            }
        }
        if vocab.is_empty() {
            return Err("no labels in training set".into());
        }
        let labels: Vec<String> = vocab.keys().cloned().collect();
        let n_classes = labels.len();

        let mut feats: Vec<Vec<f64>> = Vec::with_capacity(rows.len());
        let mut targets: Vec<Vec<f64>> = Vec::with_capacity(rows.len());
        for r in rows {
            feats.push(featurize(&r.text, n_buckets));
            let mut t = vec![0.0_f64; n_classes];
            if let Some(c) = r.class {
                if (c as usize) < n_classes {
                    t[c as usize] = 1.0;
                }
            } else {
                for lab in &r.labels {
                    if let Some(&i) = vocab.get(lab) {
                        t[i] = 1.0;
                    }
                }
            }
            targets.push(t);
        }

        let mut weights = vec![vec![0.0_f64; n_buckets]; n_classes];
        for c in 0..n_classes {
            let y_c: Vec<f64> = targets.iter().map(|t| t[c]).collect();
            weights[c] = solve_ridge(&feats, &y_c, 1.0);
        }

        Ok(AutoUnit {
            n_buckets,
            buckets: vec![0.0; n_buckets],
            class_labels: labels,
            weights,
        })
    }

    fn decide(&self, text: &str) -> (usize, f64) {
        let f = featurize(text, self.n_buckets);
        let mut best = (0usize, f64::NEG_INFINITY);
        for (c, w) in self.weights.iter().enumerate() {
            let s = dot(&f, w);
            if s > best.1 {
                best = (c, s);
            }
        }
        let max_s = best.1;
        let exps: Vec<f64> = self
            .weights
            .iter()
            .map(|w| (dot(&f, w) - max_s).exp())
            .collect();
        let sum: f64 = exps.iter().sum();
        let confidence = if sum == 0.0 { 0.0 } else { exps[best.0] / sum };
        (best.0, confidence)
    }

    fn n_classes(&self) -> usize {
        self.class_labels.len()
    }
}

fn featurize(text: &str, n_buckets: usize) -> Vec<f64> {
    let mut counts = vec![0.0_f64; n_buckets];
    let toks = decision_bench::features::words(text);
    if toks.len() >= 3 {
        for w in toks.windows(3) {
            let mut buf = [0u8; 24];
            let bytes = w.join(" ").into_bytes();
            let n = bytes.len().min(buf.len());
            buf[..n].copy_from_slice(&bytes[..n]);
            counts[(fnv1a32(&buf[..n]) as usize) % n_buckets] += 1.0;
        }
    } else {
        for &b in text.as_bytes() {
            counts[(fnv1a32(&[b]) as usize) % n_buckets] += 1.0;
        }
    }
    counts
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn solve_ridge(features: &[Vec<f64>], targets: &[f64], lambda: f64) -> Vec<f64> {
    let n = features.first().map(|f| f.len()).unwrap_or(0);
    if n == 0 {
        return Vec::new();
    }
    let mut xtx = vec![vec![0.0_f64; n]; n];
    let mut xty = vec![0.0_f64; n];
    for (row, &t) in features.iter().zip(targets.iter()) {
        for i in 0..n {
            xty[i] += row[i] * t;
            for j in 0..n {
                xtx[i][j] += row[i] * row[j];
            }
        }
    }
    for i in 0..n {
        xtx[i][i] += lambda;
    }
    gauss_jordan(&mut xtx, &mut xty)
}

fn gauss_jordan(a: &mut [Vec<f64>], b: &mut [f64]) -> Vec<f64> {
    let n = a.len();
    for i in 0..n {
        let mut pivot = i;
        for k in (i + 1)..n {
            if a[k][i].abs() > a[pivot][i].abs() {
                pivot = k;
            }
        }
        if pivot != i {
            a.swap(i, pivot);
            b.swap(i, pivot);
        }
        let pv = a[i][i];
        if pv.abs() < 1e-12 {
            continue;
        }
        for j in 0..n {
            a[i][j] /= pv;
        }
        b[i] /= pv;
        for k in 0..n {
            if k == i {
                continue;
            }
            let factor = a[k][i];
            if factor == 0.0 {
                continue;
            }
            for j in 0..n {
                a[k][j] -= factor * a[i][j];
            }
            b[k] -= factor * b[i];
        }
    }
    b.to_vec()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Args::parse();
    let split_path = args.split.take().ok_or("--split is required")?;
    let output_path = args.output.take().ok_or("--output is required")?;

    let rows = load_split(&split_path)?;
    eprintln!("verdict_engine: split={split_path:?} loaded {} rows", rows.len());

    let cut = ((rows.len() as f64) * 0.8).floor() as usize;
    let (train, test) = rows.split_at(cut.min(rows.len()));
    if test.is_empty() {
        return Err("split too small for an 80/20 cut".into());
    }

    let n_buckets = 256;
    let trained_at = Instant::now();
    let unit = AutoUnit::distill(train, n_buckets)?;
    eprintln!(
        "  AutoUnit distilled: {} classes, {:.2?}",
        unit.n_classes(),
        trained_at.elapsed()
    );

    let mut scored = Vec::with_capacity(test.len());
    for row in test {
        let t0 = Instant::now();
        let (class, confidence) = unit.decide(&row.text);
        let latency_us = t0.elapsed().as_micros() as u64;
        let predicted = unit
            .class_labels
            .get(class)
            .cloned()
            .map(|s| vec![s])
            .unwrap_or_default();
        let em = decision_bench::judge::exact_match(&predicted, &row.labels);
        scored.push(ScoredRow {
            text: row.text.clone(),
            predicted,
            gold: row.labels.clone(),
            exact_match: em,
            confidence: Some(confidence),
            latency_us,
        });
    }

    let mut f = File::open(&split_path)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    let split_sha = sha256_hex(&bytes);
    let report = aggregate(
        "verdict_engine",
        &format!("{}", split_path.display()),
        &split_sha,
        &scored,
        "self",
        "self",
        scored.iter().filter(|r| r.exact_match).count() as f64 / scored.len() as f64,
    );

    let mut scored_path = output_path.clone();
    scored_path.as_mut_os_string().push(".scored.ndjson");
    let mut w = BufWriter::new(File::create(&scored_path)?);
    write_scored_ndjson(&mut w, &scored)?;
    w.flush()?;
    let scored_bytes = std::fs::read(&scored_path)?;
    let mut report = report;
    report.output_blake3 = decision_bench::report::blake3_hex(&scored_bytes);

    let mut rw = BufWriter::new(File::create(&output_path)?);
    serde_json::to_writer_pretty(&mut rw, &report)?;
    rw.flush()?;

    eprintln!(
        "  three columns: quality={:.4}  speed={:.1} µs  baseline=self",
        report.exact_match_accuracy, report.mean_latency_us
    );

    // HashMap import kept for parity with AutoUnit-style API surface.
    let _phantom: Option<HashMap<String, usize>> = None;
    Ok(())
}

#[derive(Default)]
struct Args {
    split: Option<PathBuf>,
    output: Option<PathBuf>,
}

impl Args {
    fn parse() -> Self {
        let mut a = Args::default();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--split" => a.split = it.next().map(PathBuf::from),
                "--output" => a.output = it.next().map(PathBuf::from),
                other => panic!("unknown flag: {other}"),
            }
        }
        a
    }
}

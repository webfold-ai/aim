//! REG-4 reservoir baseline CLI.
//!
//! Usage:
//!   cargo run --release --bin reservoir_baseline -- \
//!     --split   splits/fast_decisions/banking77.test.ndjson \
//!     --output  results/banking77.reservoir.json
//!
//! Streams the split (NDJSON), trains a reservoir on the first 80 %,
//! predicts the rest, writes a three-column report to `--output` and the
//! per-row scored NDJSON to `<output>.scored.ndjson`.

use decision_bench::captures::load_split;
use decision_bench::report::{aggregate, sha256_hex, write_scored_ndjson};
use decision_bench::reservoir::Reservoir;
use decision_bench::schema::{Row, ScoredRow};

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Args::parse();
    let split_path = args
        .split
        .take()
        .ok_or("--split is required")?;
    let output_path = args
        .output
        .take()
        .ok_or("--output is required")?;
    let seed = args.seed.unwrap_or(0xC0FFEE);

    eprintln!("reservoir_baseline: split={split_path:?} seed={seed}");

    let rows = load_split(&split_path)?;
    eprintln!("  loaded {} rows", rows.len());

    // 80/20 train/test, positional (matches modelfold::auto::holdout_cut's
    // discipline — order matters for reproducibility).
    let cut = ((rows.len() as f64) * 0.8).floor() as usize;
    let (train, test) = rows.split_at(cut.min(rows.len()));
    if test.is_empty() {
        return Err("split too small for an 80/20 cut".into());
    }

    let trained_at = Instant::now();
    let reservoir = Reservoir::train(train, seed);
    eprintln!(
        "  trained {} classes in {:.2?} (n_buckets={}, n_features={})",
        reservoir.n_classes(),
        trained_at.elapsed(),
        decision_bench::reservoir::N_BUCKETS,
        decision_bench::reservoir::N_FEATURES,
    );

    // Score every test row.
    let mut scored = Vec::with_capacity(test.len());
    for row in test {
        let t0 = Instant::now();
        let (_class, labels, confidence) = reservoir.predict(&row.text);
        let latency_us = t0.elapsed().as_micros() as u64;
        let em = decision_bench::judge::exact_match(&labels, &row.labels);
        scored.push(ScoredRow {
            text: row.text.clone(),
            predicted: labels,
            gold: row.labels.clone(),
            exact_match: em,
            confidence: Some(confidence),
            latency_us,
        });
    }

    // Split hash.
    let mut f = File::open(&split_path)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    let split_sha = sha256_hex(&bytes);

    // The reservoir IS the baseline; we compare it to itself in the report.
    let report = aggregate(
        "reservoir_baseline",
        &format!("{}", split_path.display()),
        &split_sha,
        &scored,
        "self", // output_blake3 below will be replaced
        "self",
        scored.iter().filter(|r| r.exact_match).count() as f64 / scored.len() as f64,
    );

    // Write scored NDJSON + sidecar report.
    let mut scored_path = output_path.clone();
    scored_path.as_mut_os_string().push(".scored.ndjson");
    let mut w = BufWriter::new(File::create(&scored_path)?);
    write_scored_ndjson(&mut w, &scored)?;
    w.flush()?;

    // Recompute BLAKE3 over the on-disk scored NDJSON so the report's
    // lock hash is reproducible (regenerate on file, not on memory).
    let scored_bytes = std::fs::read(&scored_path)?;
    let output_blake3 = decision_bench::report::blake3_hex(&scored_bytes);
    let mut report = report;
    report.output_blake3 = output_blake3;

    let report_path = output_path.clone();
    let mut rw = BufWriter::new(File::create(&report_path)?);
    serde_json::to_writer_pretty(&mut rw, &report)?;
    rw.flush()?;

    eprintln!(
        "  wrote {} scored rows -> {}\n  wrote report -> {}",
        scored.len(),
        scored_path.display(),
        report_path.display()
    );
    eprintln!(
        "  three columns: quality={:.4}  speed={:.1} µs  baseline=self",
        report.exact_match_accuracy, report.mean_latency_us
    );

    Ok(())
}

#[derive(Default)]
struct Args {
    split: Option<PathBuf>,
    output: Option<PathBuf>,
    seed: Option<u64>,
}

impl Args {
    fn parse() -> Self {
        let mut a = Args::default();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--split" => a.split = it.next().map(PathBuf::from),
                "--output" => a.output = it.next().map(PathBuf::from),
                "--seed" => a.seed = it.next().and_then(|s| s.parse().ok()),
                other => panic!("unknown flag: {other}"),
            }
        }
        a
    }
}

// Silence unused-import lints for types only used in trait bounds.
#[allow(dead_code)]
fn _silence(_b: BufReader<File>, _r: Row) {}

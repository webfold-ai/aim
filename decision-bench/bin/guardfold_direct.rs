//! guardfold-direct CLI: a Jaccard-centroid classifier over our own
//! FNV-1a-32 hashed-word-trigram Sketch (same algorithm as the original
//! guardfold::Sketch, re-implemented locally to keep this bench
//! self-contained).
//!
//! Algorithm: for each class c, build a `Sketch` whose hash set is the
//! UNION of all training-row sketches whose label includes c. For each
//! test row, score `Jaccard(test_sketch, centroid_c)` for every c and
//! pick argmax.

use decision_bench::captures::load_split;
use decision_bench::features::{jaccard_distance, Sketch};
use decision_bench::report::{aggregate, sha256_hex, write_scored_ndjson};
use decision_bench::schema::ScoredRow;

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Args::parse();
    let split_path = args.split.take().ok_or("--split is required")?;
    let output_path = args.output.take().ok_or("--output is required")?;

    let rows = load_split(&split_path)?;
    eprintln!("guardfold_direct: split={split_path:?} loaded {} rows", rows.len());

    let cut = ((rows.len() as f64) * 0.8).floor() as usize;
    let (train, test) = rows.split_at(cut.min(rows.len()));
    if test.is_empty() {
        return Err("split too small for an 80/20 cut".into());
    }

    let t0 = Instant::now();
    let mut class_hashes: BTreeMap<String, HashSet<u32>> = BTreeMap::new();
    for r in train {
        let s = Sketch::of(&r.text);
        for lab in &r.labels {
            class_hashes
                .entry(lab.clone())
                .or_default()
                .extend(s.hashes().iter().copied());
        }
    }
    let class_centroids: Vec<(String, HashSet<u32>)> = class_hashes.into_iter().collect();
    eprintln!(
        "  built {} class centroids in {:.2?}",
        class_centroids.len(),
        t0.elapsed()
    );

    let mut scored = Vec::with_capacity(test.len());
    for row in test {
        let t_row = Instant::now();
        let test_sketch = Sketch::of(&row.text);
        let mut best: Option<(&str, f64)> = None;
        for (label, hashes) in &class_centroids {
            let centroid = Sketch(hashes.iter().copied().collect());
            let dist = jaccard_distance(&test_sketch, &centroid);
            let sim = 1.0 - dist;
            match best {
                Some((_, s)) if s >= sim => {}
                _ => best = Some((label.as_str(), sim)),
            }
        }
        let (label, sim) = best.unwrap_or(("", 0.0));
        let predicted = if label.is_empty() {
            Vec::new()
        } else {
            vec![label.to_string()]
        };
        let em = decision_bench::judge::exact_match(&predicted, &row.labels);
        scored.push(ScoredRow {
            text: row.text.clone(),
            predicted,
            gold: row.labels.clone(),
            exact_match: em,
            confidence: Some(sim),
            latency_us: t_row.elapsed().as_micros() as u64,
        });
    }

    let mut f = File::open(&split_path)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    let split_sha = sha256_hex(&bytes);
    let report = aggregate(
        "guardfold_direct",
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

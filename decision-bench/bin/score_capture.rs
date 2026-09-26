//! score_capture CLI: scores a pre-captured model NDJSON against a
//! gold split. Used for every external model (GLiNER family, Laya,
//! SemIf, JevK5, GLiFormer, OpenJev, AnyJev, TypeSafe/Jev).
//!
//! The Python capture scripts in `captures/` are one-shot, network-
//! optional. This binary is fully offline and model-free.
//!
//! Usage:
//!   cargo run --release --bin score_capture -- \
//!     --model     gliner25-decide \
//!     --capture   captures/banking77.gliner25_decide.jsonl \
//!     --split     splits/fast_decisions/banking77.test.ndjson \
//!     --output    results/banking77.gliner25_decide.json
//!
//! Optional:
//!   --baseline-json PATH  Read the baseline accuracy from a previous
//!                         report (so the three-column `delta_vs_baseline_pp`
//!                         is filled in instead of left at 0).

use decision_bench::captures::{join_to_scored, load_capture, load_split};
use decision_bench::report::{aggregate, sha256_hex, write_scored_ndjson};

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    let model = args.model.ok_or("--model is required")?;
    let capture_path = args.capture.ok_or("--capture is required")?;
    let split_path = args.split.ok_or("--split is required")?;
    let output_path = args.output.ok_or("--output is required")?;
    let baseline_json = args.baseline_json;

    eprintln!(
        "score_capture: model={model} capture={capture_path:?} split={split_path:?}"
    );

    let started = Instant::now();
    let gold = load_split(&split_path)?;
    let capture = load_capture(&capture_path)?;
    eprintln!(
        "  loaded {} gold rows + {} capture rows ({:.2?})",
        gold.len(),
        capture.len(),
        started.elapsed()
    );

    let (scored, misses) = join_to_scored(capture, &gold);
    if !misses.is_empty() {
        eprintln!(
            "  warning: {} gold rows had no capture match (first 5: {:?})",
            misses.len(),
            misses.iter().take(5).collect::<Vec<_>>()
        );
    }
    if scored.is_empty() {
        return Err("no rows scored — capture and split don't overlap".into());
    }

    let mut f = File::open(&split_path)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    let split_sha = sha256_hex(&bytes);

    let (baseline_name, baseline_em) = match baseline_json {
        Some(p) => {
            let s = std::fs::read_to_string(&p)?;
            let r: decision_bench::schema::Report = serde_json::from_str(&s)?;
            (r.backend, r.exact_match_accuracy)
        }
        None => ("none".to_string(), 0.0),
    };

    let report = aggregate(
        &model,
        &format!("{}", split_path.display()),
        &split_sha,
        &scored,
        "self", // overwritten below
        &baseline_name,
        baseline_em,
    );

    // Persist.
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
        "  three columns: quality={:.4}  speed={:.1} µs  baseline={}: {:.4} ({:+.4} pp)",
        report.exact_match_accuracy,
        report.mean_latency_us,
        baseline_name,
        baseline_em,
        report.delta_vs_baseline_pp
    );
    Ok(())
}

#[derive(Default)]
struct Args {
    model: Option<String>,
    capture: Option<PathBuf>,
    split: Option<PathBuf>,
    output: Option<PathBuf>,
    baseline_json: Option<PathBuf>,
}

impl Args {
    fn parse() -> Self {
        let mut a = Args::default();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--model" => a.model = it.next(),
                "--capture" => a.capture = it.next().map(PathBuf::from),
                "--split" => a.split = it.next().map(PathBuf::from),
                "--output" => a.output = it.next().map(PathBuf::from),
                "--baseline-json" => a.baseline_json = it.next().map(PathBuf::from),
                other => panic!("unknown flag: {other}"),
            }
        }
        a
    }
}

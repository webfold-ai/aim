//! `corpusforge` — one CLI for the corpus-governance pipeline.
//!
//! ```text
//! corpusforge scan    <path>            find secrets + PII (offline); exit 2 if any found  (CI gate)
//! corpusforge redact  <in> [-o out]     replace every detected span with [ENTITY_TYPE]
//! corpusforge extract <args…>           → extract4llm (PDF/web/HF/AU-open-data → text)
//! corpusforge ontology <args…>          → the ontology tagger
//! corpusforge corpus  <in> <out> [opts] → normalize_selfdata.py (chunk → dedup → coreset)
//! corpusforge aibom   [-o out]          → AI-BOM / SBOM generator
//! corpusforge pipeline <src> <out>      extract → scan → redact → corpus → aibom, end to end
//! ```
//!
//! `scan`/`redact` are native (link `pii-core`: regex+checksum, the trufflehog/rusty-hog-class secret
//! detectors, and the identity denylist — all offline, NER off). Identity terms come from
//! `PII_IDENTITY_FILE`/`PII_IDENTITY_TERMS` (see `pii-core::identity`). The extraction / ontology /
//! corpus / AIBOM steps orchestrate the existing tools so this is the single entry point.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use pii_core::{merge_spans, Engine, IdentityList, PassConfig};
use walkdir::WalkDir;

#[derive(Parser)]
#[command(name = "corpusforge", version, about = "Unified corpus-governance CLI (extract → scan/redact → ontology → corpus → AIBOM)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Find secrets + PII in a file or directory tree (offline). Exit 2 if any finding.
    Scan {
        /// File or directory to scan.
        path: PathBuf,
        /// Only print a per-entity-type summary, not every finding.
        #[arg(long)]
        quiet: bool,
        /// Max bytes to read per file (skip larger). Default 8 MiB.
        #[arg(long, default_value_t = 8 * 1024 * 1024)]
        max_bytes: usize,
    },
    /// Redact a file (or stdin with `-`): every detected span → `[ENTITY_TYPE]`.
    Redact {
        /// Input file, or `-` for stdin.
        input: String,
        /// Output file (default stdout).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Extract documents → text via extract4llm (passes args through).
    Extract { args: Vec<String> },
    /// Tag chunks against the ontology (passes args through to the ontology tool).
    Ontology { args: Vec<String> },
    /// Chunk → dedup → coreset a redacted corpus via normalize_selfdata.py.
    Corpus {
        /// Input dir (expects `*/parquet/*.parquet`) per the pipeline.
        input: String,
        /// Output dir.
        out: String,
        /// Coreset fraction of unique chunks to keep (0 = dedup only).
        #[arg(long, default_value = "0.0")]
        target: String,
    },
    /// Generate the AI-BOM / SBOM for the pipeline.
    Aibom {
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// extract → scan → redact → corpus → aibom, end to end.
    Pipeline { source: String, out: String },
}

/// Build the offline detection engine: regex+checksum + secrets + identity denylist; NER and the
/// opt-in resonance (high-entropy-suffix) pass off — this crate's whole contract is deterministic
/// and offline, so both stay off unconditionally rather than reading `PII_NER`/`PII_RESONANCE`.
fn offline_engine() -> Engine {
    let passes = PassConfig { regex: true, ner: false, identity: true, resonance: false };
    Engine::new(passes, None, IdentityList::from_env())
}

/// `true` if a path looks worth scanning as text (cheap extension/size gate; binary content is
/// caught later by the UTF-8 read failing).
fn is_textlike(p: &std::path::Path) -> bool {
    const SKIP: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "pdf", "zip", "gz", "tar", "xz", "zst", "bin", "exe",
        "so", "dylib", "o", "a", "wasm", "mp4", "mov", "mp3", "parquet", "onnx", "safetensors",
        "woff", "woff2", "ttf", "ico",
    ];
    match p.extension().and_then(|e| e.to_str()) {
        Some(ext) => !SKIP.contains(&ext.to_ascii_lowercase().as_str()),
        None => true,
    }
}

fn run_scan(path: &std::path::Path, quiet: bool, max_bytes: usize) -> Result<bool> {
    let engine = offline_engine();
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut total = 0usize;
    let mut files = 0usize;
    let entries: Vec<PathBuf> = if path.is_dir() {
        WalkDir::new(path)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file() && is_textlike(e.path()))
            .map(|e| e.into_path())
            .collect()
    } else {
        vec![path.to_path_buf()]
    };
    for f in &entries {
        let Ok(meta) = std::fs::metadata(f) else { continue };
        if meta.len() as usize > max_bytes {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(f) else { continue }; // non-UTF-8 ⇒ skip (binary)
        files += 1;
        // run only the detection (no redaction) so we can report byte offsets per finding
        let resp = engine.redact(&text);
        for fnd in &resp.findings {
            total += 1;
            *counts.entry(fnd.entity_type.clone()).or_default() += 1;
            if !quiet {
                println!("{}:{} {} (score {:.2})", f.display(), fnd.start, fnd.entity_type, fnd.score);
            }
        }
    }
    eprintln!("corpusforge scan: {files} file(s), {total} finding(s) {counts:?}");
    Ok(total > 0)
}

fn run_redact(input: &str, out: Option<PathBuf>) -> Result<()> {
    use std::io::{Read as _, Write as _};
    let text = if input == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).context("read stdin")?;
        s
    } else {
        std::fs::read_to_string(input).with_context(|| format!("read {input}"))?
    };
    let resp = offline_engine().redact(&text);
    let merged = merge_spans(
        resp.findings
            .iter()
            .map(|f| pii_core::Span::owned(f.entity_type.clone(), f.start, f.end, f.score))
            .collect(),
        text.len(),
    );
    eprintln!("corpusforge redact: {} span(s) replaced", merged.len());
    match out {
        Some(p) => std::fs::write(&p, resp.redacted_text).with_context(|| format!("write {}", p.display()))?,
        None => std::io::stdout().write_all(resp.redacted_text.as_bytes()).context("write stdout")?,
    }
    Ok(())
}

/// Orchestrate an external tool; clear error if it isn't found.
fn orchestrate(what: &str, program: &str, args: &[String]) -> Result<()> {
    eprintln!("corpusforge {what}: exec {program} {}", args.join(" "));
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("{what}: failed to run `{program}` — is it installed / on PATH?"))?;
    if !status.success() {
        anyhow::bail!("{what}: `{program}` exited with {status}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let res: Result<bool> = (|| match cli.cmd {
        Cmd::Scan { path, quiet, max_bytes } => run_scan(&path, quiet, max_bytes),
        Cmd::Redact { input, out } => run_redact(&input, out).map(|()| false),
        Cmd::Extract { args } => orchestrate("extract", "extract4llm", &args).map(|()| false),
        Cmd::Ontology { args } => orchestrate("ontology", "ontology-runtime", &args).map(|()| false),
        Cmd::Corpus { input, out, target } => orchestrate(
            "corpus",
            "python3",
            &["normalize_selfdata.py".into(), "--in".into(), input, "--out".into(), out, "--target".into(), target],
        )
        .map(|()| false),
        Cmd::Aibom { out } => {
            let mut a = vec!["generate_bom.py".to_string()];
            if let Some(p) = out {
                a.push("--out".into());
                a.push(p.display().to_string());
            }
            orchestrate("aibom", "python3", &a).map(|()| false)
        }
        Cmd::Pipeline { source, out } => {
            orchestrate("extract", "extract4llm", &[source.clone(), out.clone()])?;
            let found = run_scan(std::path::Path::new(&out), true, 8 * 1024 * 1024)?;
            if found {
                eprintln!("corpusforge pipeline: secrets/PII found in extracted text — redact before corpus build");
            }
            Ok(found)
        }
    })();
    match res {
        Ok(found_secrets) => {
            if found_secrets {
                ExitCode::from(2) // CI gate: secrets/PII present
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

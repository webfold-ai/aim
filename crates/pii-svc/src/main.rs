//! `pii-svc` — the sovereign-Rust PII detection/redaction HTTP service.
//!
//! A drop-in self-hosted backend for `pademelon`, speaking the same contract as the
//! `pademelon-pii-worker` (Cloudflare):
//!
//! ```text
//! GET  /healthz                       -> 200 "ok"
//! POST /redact   { "text": "..." }    -> 200 { "redacted_text": "...",
//!                                              "findings": [ { "entity_type", "start", "end", "score" }, ... ] }
//! ```
//!
//! Optional bearer auth: if `PII_SVC_TOKEN` is set, `/redact` requires `Authorization: Bearer <token>`.
//! Listens on `0.0.0.0:${PII_SVC_PORT:-7780}`. Detection config (`PII_REGEX`, `PII_NER`,
//! `PII_MODEL_ID`, `PII_LABELS`) is read by `pii_core::Engine::from_env`.
//!
//! Logs → stderr; level via `RUST_LOG` (default `info`). If `OTEL_EXPORTER_OTLP_ENDPOINT` is set,
//! spans also export there (OTLP/HTTP, batched); `OTEL_SERVICE_NAME` overrides the resource name
//! (default `pii-svc`). Drains in-flight requests on Ctrl-C / `SIGTERM` so the exporter flushes.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use opentelemetry_otlp::WithExportConfig as _;
use pii_core::{Engine, RedactRequest, RedactResponse};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::Layer as _;

const DEFAULT_PORT: u16 = 7780;

struct AppState {
    engine: Engine,
    /// `Some(token)` -> `/redact` requires `Authorization: Bearer <token>`.
    token: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // One-shot batch mode: `pii-svc --stdin` reads stdin, redacts, writes redacted text to stdout
    // and a per-entity-type finding summary to stderr. Honors the same env (PII_NER, PII_IDENTITY_FILE,
    // …) as the server. Useful for corpus/self-data redaction without an HTTP round-trip.
    if std::env::args().any(|a| a == "--stdin") {
        return redact_stdin();
    }
    // Recursive scanner: `pii-svc scan [PATH...]` walks files, reports PII/secret findings as
    // `path:line  ENTITY_TYPE`, and exits non-zero if any credential is found (CI gate). The
    // sovereign trufflehog/gitleaks replacement — same detectors as the redact API.
    if std::env::args().nth(1).as_deref() == Some("scan") {
        return run_scan(
            std::env::args()
                .skip(2)
                .filter(|a| !a.starts_with('-'))
                .collect(),
        );
    }
    // Corpus quality probe: `pii-svc probe-corpus <path>` measures whether a corpus is a good
    // prose model for the resonance pass (PII_RESONANCE_PROSE). Exits non-zero if "poor".
    if std::env::args().nth(1).as_deref() == Some("probe-corpus") {
        return run_probe_corpus();
    }
    let otel = init_telemetry();

    let port: u16 = match std::env::var("PII_SVC_PORT") {
        Ok(v) => v
            .trim()
            .parse()
            .with_context(|| format!("PII_SVC_PORT is not a u16: {v:?}"))?,
        Err(_) => DEFAULT_PORT,
    };
    let token = std::env::var("PII_SVC_TOKEN")
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());

    // Build the engine up front — this may download/load the GLiNER model (fail-soft inside).
    let engine = Engine::from_env();
    tracing::info!(
        ner_active = engine.ner_active(),
        auth = token.is_some(),
        "pii-svc starting"
    );
    let state = Arc::new(AppState { engine, token });

    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/", get(healthz))
        .route("/redact", post(redact))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;
    if let Some(p) = otel {
        let _ = p.shutdown(); // flush pending spans
    }
    tracing::info!("pii-svc stopped");
    Ok(())
}

/// Init the global `tracing` subscriber: env-filter (`RUST_LOG`, default `info`) + a stderr fmt
/// layer + — if `OTEL_EXPORTER_OTLP_ENDPOINT` is set — an OTLP/HTTP batch span exporter. Returns
/// the tracer provider, if any, so `main` can `shutdown()` it (flush) on the way out.
fn init_telemetry() -> Option<opentelemetry_sdk::trace::TracerProvider> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let fmt = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .boxed();
    let provider: Option<opentelemetry_sdk::trace::TracerProvider> =
        std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
            .ok()
            .filter(|e| !e.trim().is_empty())
            .and_then(|endpoint| {
                let service = std::env::var("OTEL_SERVICE_NAME")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "pii-svc".to_owned());
                let exporter = opentelemetry_otlp::SpanExporter::builder()
                    .with_http()
                    .with_endpoint(format!("{}/v1/traces", endpoint.trim_end_matches('/')))
                    .build()
                    .ok()?; // exporter-build failure ⇒ run without trace export
                let resource = opentelemetry_sdk::Resource::new([opentelemetry::KeyValue::new(
                    "service.name",
                    service,
                )]);
                let p = opentelemetry_sdk::trace::TracerProvider::builder()
                    .with_batch_exporter(exporter, opentelemetry_sdk::runtime::Tokio)
                    .with_resource(resource)
                    .build();
                opentelemetry::global::set_tracer_provider(p.clone());
                Some(p)
            });
    let otel_layer = provider.as_ref().map(|p| {
        use opentelemetry::trace::TracerProvider as _;
        tracing_opentelemetry::layer().with_tracer(p.tracer("pii-svc"))
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt)
        .with(otel_layer)
        .init();
    provider
}

/// `pii-svc --stdin`: read all of stdin, redact via [`Engine::from_env`], print `redacted_text` to
/// stdout and a `{entity_type: count}` summary to stderr. Exit non-zero only on I/O failure.
#[allow(clippy::print_stdout, clippy::print_stderr)]
fn redact_stdin() -> anyhow::Result<()> {
    use std::collections::BTreeMap;
    use std::io::{Read as _, Write as _};
    let engine = Engine::from_env();
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("read stdin")?;
    let resp = engine.redact(&text);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for f in &resp.findings {
        *counts.entry(f.entity_type.clone()).or_default() += 1;
    }
    eprintln!("pii-svc redaction findings: {counts:?}");
    let mut out = std::io::stdout().lock();
    out.write_all(resp.redacted_text.as_bytes())
        .context("write stdout")?;
    Ok(())
}

/// `pii-svc scan [PATH...]` — walk the paths (default `.`), redact-scan each UTF-8 file via
/// [`Engine::from_env`], print `path:line  ENTITY_TYPE [SECRET]` per finding + a summary to stderr.
/// Exits `1` if any credential (`API_KEY`/`PRIVATE_KEY`/`JWT`/`SECRET`) is found — the CI gate.
#[allow(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::items_after_statements,
    clippy::unnecessary_wraps
)]
fn run_scan(mut paths: Vec<String>) -> anyhow::Result<()> {
    const SECRET_TYPES: &[&str] = &["API_KEY", "PRIVATE_KEY", "JWT", "SECRET"];
    use std::collections::BTreeMap;
    if paths.is_empty() {
        paths.push(".".to_owned());
    }
    let engine = Engine::from_env();
    let mut files = Vec::new();
    for p in &paths {
        collect_files(std::path::Path::new(p), &mut files);
    }
    let (mut total, mut secret_hits) = (0usize, 0usize);
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    for f in &files {
        let Ok(bytes) = std::fs::read(f) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        }; // skip binary
        let resp = engine.redact(&text);
        for fd in &resp.findings {
            let line = text
                .get(..fd.start)
                .map_or(1, |s| s.bytes().filter(|&b| b == b'\n').count() + 1);
            let is_secret = SECRET_TYPES.contains(&fd.entity_type.as_str());
            secret_hits += usize::from(is_secret);
            total += 1;
            *by_type.entry(fd.entity_type.clone()).or_default() += 1;
            println!(
                "{}:{}  {}{}",
                f.display(),
                line,
                fd.entity_type,
                if is_secret { "  [SECRET]" } else { "" }
            );
        }
    }
    eprintln!(
        "scanned {} files — {total} findings {by_type:?}",
        files.len()
    );
    if secret_hits > 0 {
        eprintln!("FAIL: {secret_hits} credential finding(s)");
        std::process::exit(1);
    }
    Ok(())
}

/// `pii-svc probe-corpus <path>` — measure how suitable a corpus is for `PII_RESONANCE_PROSE`.
///
/// - drag %: RE-PAIR compression ratio (higher = more repetitive structure = better)
/// - bits/byte: unigram entropy H₁ (lower = more natural-language skew = better; English ≈ 5–5.5,
///   random / binary / compressed ≈ 8.0)
/// - fold %: `(8 − H₁) / 8 × 100` — how far the byte distribution departs from uniform
///
/// Exits `1` if the corpus rates "poor" (fold < 10%, H₁ > 7.2 bits) — usable as a CI gate on
/// corpus quality.
#[allow(clippy::print_stdout, clippy::print_stderr)]
fn run_probe_corpus() -> anyhow::Result<()> {
    use pii_core::resonance::probe_corpus;
    let path = std::env::args().nth(2).ok_or_else(|| {
        anyhow::anyhow!("usage: pii-svc probe-corpus <path>")
    })?;
    let bytes = std::fs::read(&path).with_context(|| format!("read {path:?}"))?;
    let q = probe_corpus(&bytes);
    println!("drag         {drag}%      (RE-PAIR compression)", drag = q.drag_pct);
    println!("bits/byte    {bpb:.2}     (unigram entropy; English ≈ 5–5.5, random ≈ 8.0)", bpb = q.bits_per_byte);
    println!("fold         {fold:.1}%     ((8 − H₁) / 8 × 100)", fold = q.fold_pct);
    println!("rating       {rating}", rating = q.rating);
    if q.rating == "poor" {
        eprintln!("WARN: corpus quality is 'poor' — resonance pass will produce false positives");
        std::process::exit(1);
    }
    Ok(())
}

/// Recursively collect scannable files, skipping VCS/build/dep noise and files > 5 MB.
fn collect_files(p: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    const SKIP: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        ".venv",
        "venv",
        "dist",
        "build",
        ".next",
        "__pycache__",
    ];
    if p.is_dir() {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if SKIP.contains(&name) {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                collect_files(&e.path(), out);
            }
        }
    } else if p.is_file() && p.metadata().is_ok_and(|m| m.len() <= 5_000_000) {
        out.push(p.to_path_buf());
    }
}

async fn healthz() -> &'static str {
    "ok"
}

async fn redact(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Result<Json<RedactRequest>, axum::extract::rejection::JsonRejection>,
) -> axum::response::Response {
    if let Some(expected) = &state.token {
        let ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| constant_time_eq(t.trim(), expected));
        if !ok {
            return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    }
    let Ok(Json(req)) = body else {
        return (
            StatusCode::BAD_REQUEST,
            "expected JSON body { \"text\": \"...\" }",
        )
            .into_response();
    };
    let resp: RedactResponse = state.engine.redact(&req.text);
    (StatusCode::OK, Json(resp)).into_response()
}

/// Length-checked, byte-wise constant-time compare for the bearer token. Not constant-time across
/// *length* differences, which is fine here (the secret's length is not itself sensitive).
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "failed to install Ctrl-C handler");
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => tracing::error!(error = %e, "failed to install SIGTERM handler"),
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

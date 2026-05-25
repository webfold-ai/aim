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

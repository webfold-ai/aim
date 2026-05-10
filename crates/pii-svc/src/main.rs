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

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use pii_core::{Engine, RedactRequest, RedactResponse};

const DEFAULT_PORT: u16 = 7780;

struct AppState {
    engine: Engine,
    /// `Some(token)` -> `/redact` requires `Authorization: Bearer <token>`.
    token: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let port: u16 = match std::env::var("PII_SVC_PORT") {
        Ok(v) => v.trim().parse().with_context(|| format!("PII_SVC_PORT is not a u16: {v:?}"))?,
        Err(_) => DEFAULT_PORT,
    };
    let token = std::env::var("PII_SVC_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());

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
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("bind {addr}"))?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;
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
    let Json(req) = match body {
        Ok(j) => j,
        Err(_) => return (StatusCode::BAD_REQUEST, "expected JSON body { \"text\": \"...\" }").into_response(),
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

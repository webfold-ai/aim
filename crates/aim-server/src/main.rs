//! `aim-server` binary entry point. Env-var-only config; missing
//! required vars fail startup with a clear message.
//!
//! iter-16b: the binary uses `aim-core::StubVerifier` until iter-16c
//! lands the AIM-native `ZeroidResolver` / `LogtoResolver` /
//! `KanidmResolver` impls. The default stub is **deny-all** so the
//! binary boots safely without an `IdP`.

use std::sync::Arc;

use aim_core::{MemoryStore, StubIssuer, StubVerifier};
use anyhow::{Context, Result};
use tokio::net::TcpListener;

use aim_server::{router, AppState};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let bind = std::env::var("AIM_BIND").unwrap_or_else(|_| "0.0.0.0:8090".to_string());
    let issuer_url = std::env::var("AIM_ISSUER_URL")
        .context("AIM_ISSUER_URL is REQUIRED — set it to the public origin of this server")?;
    let jwks_url = std::env::var("AIM_JWKS_URL")
        .context("AIM_JWKS_URL is REQUIRED — set it to the upstream JWKS endpoint")?;
    let realm = std::env::var("AIM_REALM").unwrap_or_else(|_| "zeroid".to_string());
    if !matches!(realm.as_str(), "zeroid" | "logto" | "kanidm") {
        anyhow::bail!(
            "AIM_REALM must be one of `zeroid` | `logto` | `kanidm`, got `{realm}` \
             (real verifiers land in iter-16c; iter-16b boots a deny-all stub)"
        );
    }

    let state = AppState {
        issuer: Arc::new(StubIssuer::new()),
        // iter-16b: deny-all verifier. iter-16c re-implements the
        // realm-specific verifiers and replaces this here.
        verifier: Arc::new(StubVerifier::denying(
            "iter-16c not yet landed — no real verifier configured",
        )),
        store: Arc::new(MemoryStore::new()),
        issuer_url,
        jwks_url,
    };

    let app = router(state);
    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| format!("bind {bind}"))?;
    tracing::info!(bind = %bind, realm = %realm, "aim-server listening (stub verifier)");
    axum::serve(listener, app).await.context("axum::serve")?;
    Ok(())
}

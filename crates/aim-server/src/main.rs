//! `aim-server` — AIM HTTP binary.
//!
//! Routes (per `docs/ARCHITECTURE.md` § aim-server):
//!   POST   /oauth/token                            (token-exchange grant; iter-17)
//!   POST   /agents/{id}/tokens                     (initial agent issuance; iter-16)
//!   POST   /verify                                 (convenience verify; wire-zeroid §HTTP)
//!   GET    /.well-known/openid-configuration       (OIDC discovery)
//!   GET    /.well-known/jwks.json                  (public keyset)
//!   GET    /healthz                                (liveness, public)
//!   GET    /readyz                                 (DB + key store, mesh-only)

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use anyhow::Result;
use axum::{routing::get, Router};
use std::net::SocketAddr;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();

    let app = Router::new().route("/healthz", get(healthz));

    let addr: SocketAddr = std::env::var("AIM_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8443".into())
        .parse()?;

    info!(?addr, "aim-server starting (Phase 0 skeleton)");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}

async fn healthz() -> &'static str {
    "ok\n"
}

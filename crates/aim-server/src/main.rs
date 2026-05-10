//! `aim-server` binary entrypoint.
//!
//! Reads config from env, builds the router (see [`aim_server::build_router`]),
//! and serves it. Phase 5 fleshes out config (key-store path, issuer
//! URL, DB URL, SpiceDB endpoint) — Phase 2 uses minimal env vars and
//! sane defaults.

#![cfg_attr(not(test), deny(unsafe_code))]

use aim_core::{FileKeyStore, JwtSigner, KeyStore};
use aim_issuer::{AgentIssuer, Attestor, DefaultIssuer, StubAttestor};
use aim_server::{build_router, AppState};
use anyhow::{Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();

    let key_dir = std::env::var("AIM_KEY_STORE_PATH")
        .context("AIM_KEY_STORE_PATH must be set (directory of ES256 *.pem keys; one *.active.pem)")?;
    let issuer_url = std::env::var("AIM_ISSUER_URL").unwrap_or_else(|_| {
        "https://aim.sanguinehost.com".to_string()
    });
    let addr: SocketAddr = std::env::var("AIM_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8443".into())
        .parse()
        .context("AIM_LISTEN must be a valid socket address")?;

    let key_store: Arc<dyn KeyStore> =
        Arc::new(FileKeyStore::load(&key_dir).context("loading key store")?);
    let signer = Arc::new(JwtSigner::new(key_store.clone()));
    let issuer: Arc<dyn AgentIssuer> = Arc::new(DefaultIssuer::new(signer, issuer_url.clone()));
    let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);

    let state = AppState {
        issuer,
        attestor,
        key_store,
    };
    let app = build_router(state);

    info!(?addr, %issuer_url, "aim-server starting");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

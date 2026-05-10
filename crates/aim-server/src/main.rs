//! `aim-server` binary entrypoint.
//!
//! Reads config from env, builds the router (see [`aim_server::build_router`]),
//! and serves it.
//!
//! ## Phase 3 config (minimal)
//!
//! - `AIM_KEY_STORE_PATH` (required) — directory of ES256 `*.pem` keys,
//!   exactly one `*.active.pem`.
//! - `AIM_ISSUER_URL` (default `https://aim.sanguinehost.com`) — the
//!   `iss` of every token AIM mints.
//! - `AIM_LISTEN` (default `127.0.0.1:8443`).
//!
//! The broker's `TokenVerifier` is configured with **only AIM's own
//! issuer** (so it can verify AIM-issued agent / actor tokens). The
//! Logto (customer) and Kanidm (operator) issuer configs — needed for
//! human→agent exchanges — and the `audience → realm` map (cross-realm
//! gating) and the SpiceDB-backed `may_act` checker are Phase 5
//! deploy-recipe concerns; the broker *logic* for all of those is
//! already implemented and tested, only the binary's wiring is
//! deliberately minimal here.

#![cfg_attr(not(test), deny(unsafe_code))]

use aim_broker::{AllowAllMayActChecker, Broker, BrokerConfig, InMemoryVerifier, IssuerConfig};
use aim_core::{FileKeyStore, InMemoryIdempotency, JwtSigner, KeyStore, Realm};
use aim_issuer::{AgentIssuer, Attestor, DefaultIssuer, StubAttestor};
use aim_server::{build_router, AppState};
use anyhow::{anyhow, Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .json()
        .init();

    let key_dir = std::env::var("AIM_KEY_STORE_PATH")
        .context("AIM_KEY_STORE_PATH must be set (directory of ES256 *.pem keys; one *.active.pem)")?;
    let issuer_url =
        std::env::var("AIM_ISSUER_URL").unwrap_or_else(|_| "https://aim.sanguinehost.com".to_string());
    let addr: SocketAddr = std::env::var("AIM_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8443".into())
        .parse()
        .context("AIM_LISTEN must be a valid socket address")?;

    let key_store: Arc<dyn KeyStore> =
        Arc::new(FileKeyStore::load(&key_dir).context("loading key store")?);
    let signer = Arc::new(JwtSigner::new(key_store.clone()));

    // Issuer (Phase 2).
    let issuer: Arc<dyn AgentIssuer> = Arc::new(DefaultIssuer::new(signer.clone(), issuer_url.clone()));
    let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);

    // Broker (Phase 3) — verifier trusts AIM's own issuer only.
    let jwks = key_store.jwks().await.context("building JWKS for broker verifier")?;
    let first_jwk = jwks
        .keys
        .first()
        .ok_or_else(|| anyhow!("key store produced an empty JWKS"))?;
    let aim_issuer_cfg = IssuerConfig::from_jwk(&issuer_url, Realm::Agent, first_jwk)
        .map_err(|e| anyhow!("building AIM issuer config for broker: {e}"))?;
    let verifier = Arc::new(InMemoryVerifier::new(vec![aim_issuer_cfg]));
    let broker = Arc::new(Broker::new(
        signer,
        verifier,
        Arc::new(InMemoryIdempotency::new()),
        Arc::new(AllowAllMayActChecker),
        BrokerConfig::new(issuer_url.clone()),
    ));
    warn!(
        "broker verifier configured with AIM issuer only; Logto/Kanidm \
         issuer configs, audience→realm map, and SpiceDB may_act are \
         Phase 5 deploy-recipe wiring"
    );

    let state = AppState {
        issuer,
        attestor,
        key_store,
        broker,
    };
    let app = build_router(state);

    info!(?addr, %issuer_url, "aim-server starting");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

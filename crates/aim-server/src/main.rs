//! `aim-server` binary entrypoint.
//!
//! Reads config from env, builds the router (see [`aim_server::build_router`]),
//! and serves it.
//!
//! ## Config
//!
//! Required:
//! - `AIM_KEY_STORE_PATH` — directory of ES256 `*.pem` keys, exactly
//!   one `*.active.pem`.
//!
//! Optional:
//! - `AIM_ISSUER_URL` (default `https://aim.sanguinehost.com`) — the
//!   `iss` of every token AIM mints; also the base for the discovery
//!   document's absolute URLs.
//! - `AIM_LISTEN` (default `127.0.0.1:8443`).
//! - `AIM_TRUSTED_ISSUERS` — additional peer issuers the broker
//!   accepts subject tokens from, beyond AIM itself. Format:
//!   `;`-separated triples `url=Realm=pubkey_pem_path`, e.g.
//!   `https://customer-idp.example=Customer=/etc/aim/customer.pem;https://workforce-idp.example=Operator=/etc/aim/workforce.pem`.
//!   Realm ∈ {Customer, Operator, Agent}. Any conformant OIDC IdP
//!   whose JWKS is reachable can be configured here. AIM's own issuer
//!   (realm Agent) is always trusted, derived from the key store's
//!   JWKS.
//! - `AIM_AUDIENCE_REALMS` — audiences that map to a realm, for the
//!   cross-realm gate. Format: `;`-separated pairs `audience=Realm`,
//!   e.g. `https://admin.example=Operator`. Audiences not listed are
//!   generic resources (no cross-realm restriction).
//!
//! - `AIM_DATABASE_URL` — when set *and* the binary was built with the
//!   `postgres` feature, the idempotency cache is backed by Postgres
//!   (shared across replicas); a background task sweeps expired rows
//!   every 10 minutes. Otherwise the in-memory store is used
//!   (single-instance only).
//! - `AIM_OAUTH_RATE_PER_MIN` (default 60) — per-source-IP rate
//!   ceiling on `POST /oauth/token`.
//!
//! - `AIM_SPICEDB_ENDPOINT` + `AIM_SPICEDB_PSK` — when both set *and*
//!   the binary was built with the `spicedb` feature, `may_act`
//!   enforcement uses `SpiceDbMayActChecker` (a `CheckPermission` on
//!   `twn/agent:<actor> # may_act_as @ twn/<realm>:<subject>` over the
//!   deployed `twn-aim` schema). Otherwise `AllowAllMayActChecker` (a
//!   no-op — **not** enforcing; for dev only). A failed `SpiceDB`
//!   connect at startup is fatal (fail loud, don't fail open).
//!
//! - `AIM_WEBUI_KEY_ROTATION` — when set to `1` / `true` *and* the
//!   binary was built with the `webui` feature, the operator console
//!   may rotate the on-disk active key. Default off (rotation flows
//!   through the deploy pipeline).

#![cfg_attr(not(test), deny(unsafe_code))]

use aim_broker::{
    AllowAllMayActChecker, Broker, BrokerConfig, InMemoryVerifier, IssuerConfig, MayActChecker,
    TokenVerifier,
};
use aim_core::{FileKeyStore, IdempotencyStore, InMemoryIdempotency, JwtSigner, KeyStore, Realm};
use aim_issuer::{AgentIssuer, Attestor, DefaultIssuer, StubAttestor};
use aim_server::{build_router, AppState, OAuthRateLimiter, DEFAULT_OAUTH_RATE_PER_MIN};
use anyhow::{anyhow, Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

/// Build the idempotency store. With the `postgres` feature *and*
/// `AIM_DATABASE_URL` set, returns a `PostgresIdempotency` (shared
/// across replicas) and spawns a 10-minute `sweep_expired` task;
/// otherwise an in-memory store.
// `async` because the `postgres` branch awaits `PostgresIdempotency::connect`;
// without the feature there's no await, hence the allow.
#[cfg_attr(not(feature = "postgres"), allow(clippy::unused_async))]
async fn build_idempotency_store() -> Result<Arc<dyn IdempotencyStore>> {
    #[cfg(feature = "postgres")]
    {
        if let Ok(db_url) = std::env::var("AIM_DATABASE_URL") {
            let pg = Arc::new(
                aim_broker::PostgresIdempotency::connect(&db_url)
                    .await
                    .map_err(|e| anyhow!("connecting Postgres idempotency store: {e}"))?,
            );
            info!("idempotency backend = Postgres (shared)");
            let sweeper = pg.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(600));
                loop {
                    tick.tick().await;
                    match sweeper.sweep_expired().await {
                        Ok(n) if n > 0 => tracing::debug!(removed = n, "idempotency sweep"),
                        Ok(_) => {}
                        Err(e) => tracing::warn!(error = %e, "idempotency sweep failed"),
                    }
                }
            });
            return Ok(pg as Arc<dyn IdempotencyStore>);
        }
        warn!("AIM_DATABASE_URL unset — idempotency backend = in-memory (single-instance only)");
    }
    #[cfg(not(feature = "postgres"))]
    {
        warn!("built without the `postgres` feature — idempotency backend = in-memory");
    }
    Ok(Arc::new(InMemoryIdempotency::new()))
}

/// Build the `may_act` checker. With the `spicedb` feature *and* both
/// `AIM_SPICEDB_ENDPOINT` + `AIM_SPICEDB_PSK` set, returns a
/// `SpiceDbMayActChecker` (a failed connect here is fatal — fail loud,
/// not fail open); otherwise the no-op `AllowAllMayActChecker`.
#[cfg_attr(not(feature = "spicedb"), allow(clippy::unused_async))]
async fn build_may_act_checker() -> Result<Arc<dyn MayActChecker>> {
    #[cfg(feature = "spicedb")]
    {
        if let (Some(endpoint), Some(psk)) = (
            std::env::var("AIM_SPICEDB_ENDPOINT").ok(),
            std::env::var("AIM_SPICEDB_PSK").ok(),
        ) {
            let checker = aim_broker::SpiceDbMayActChecker::connect(&endpoint, &psk)
                .await
                .map_err(|e| anyhow!("connecting SpiceDB may_act checker: {e}"))?;
            info!(%endpoint, "may_act backend = SpiceDB (enforcing)");
            return Ok(Arc::new(checker) as Arc<dyn MayActChecker>);
        }
        warn!(
            "AIM_SPICEDB_ENDPOINT/AIM_SPICEDB_PSK unset — may_act = \
             AllowAllMayActChecker (NOT enforcing; dev only)"
        );
    }
    #[cfg(not(feature = "spicedb"))]
    {
        warn!("built without the `spicedb` feature — may_act = AllowAllMayActChecker (NOT enforcing; dev only)");
    }
    Ok(Arc::new(AllowAllMayActChecker))
}

fn parse_realm(s: &str) -> Result<Realm, String> {
    match s.trim() {
        "Customer" => Ok(Realm::Customer),
        "Operator" => Ok(Realm::Operator),
        "Agent" => Ok(Realm::Agent),
        other => Err(format!("unknown realm {other:?} (want Customer|Operator|Agent)")),
    }
}

/// Parse `AIM_TRUSTED_ISSUERS`: `;`-separated `url=Realm=path` triples.
fn parse_trusted_issuers(s: &str) -> Result<Vec<(String, Realm, String)>, String> {
    let mut out = Vec::new();
    for entry in s.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let parts: Vec<&str> = entry.split('=').collect();
        if parts.len() != 3 {
            return Err(format!("entry {entry:?} is not url=Realm=path"));
        }
        out.push((parts[0].trim().to_string(), parse_realm(parts[1])?, parts[2].trim().to_string()));
    }
    Ok(out)
}

/// Parse `AIM_AUDIENCE_REALMS`: `;`-separated `audience=Realm` pairs.
fn parse_audience_realms(s: &str) -> Result<Vec<(String, Realm)>, String> {
    let mut out = Vec::new();
    for entry in s.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let (aud, realm) = entry
            .split_once('=')
            .ok_or_else(|| format!("entry {entry:?} is not audience=Realm"))?;
        out.push((aud.trim().to_string(), parse_realm(realm)?));
    }
    Ok(out)
}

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

    // ── Issuer (Phase 2) ────────────────────────────────────────────
    let issuer: Arc<dyn AgentIssuer> = Arc::new(DefaultIssuer::new(signer.clone(), issuer_url.clone()));
    let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);

    // ── Broker (Phase 3) ────────────────────────────────────────────
    // AIM's own issuer config (always trusted), from the key store's JWKS.
    let jwks = key_store.jwks().await.context("building JWKS for broker verifier")?;
    let first_jwk = jwks
        .keys
        .first()
        .ok_or_else(|| anyhow!("key store produced an empty JWKS"))?;
    let mut issuer_configs = vec![IssuerConfig::from_jwk(&issuer_url, Realm::Agent, first_jwk)
        .map_err(|e| anyhow!("building AIM issuer config: {e}"))?];

    // Additional peer OIDC issuers (customer-realm / operator-realm) from env.
    let mut extra_issuer_count = 0usize;
    if let Ok(spec) = std::env::var("AIM_TRUSTED_ISSUERS") {
        for (url, realm, path) in
            parse_trusted_issuers(&spec).map_err(|e| anyhow!("AIM_TRUSTED_ISSUERS: {e}"))?
        {
            let pem = std::fs::read(&path)
                .with_context(|| format!("reading trusted-issuer pubkey {path:?}"))?;
            issuer_configs.push(
                IssuerConfig::from_ec_pem(&url, realm, &pem)
                    .map_err(|e| anyhow!("trusted issuer {url}: {e}"))?,
            );
            extra_issuer_count += 1;
        }
    }
    let verifier: Arc<dyn TokenVerifier> = Arc::new(InMemoryVerifier::new(issuer_configs));

    // Audience → realm map (cross-realm gate) from env.
    let mut broker_config = BrokerConfig::new(issuer_url.clone());
    let mut audience_realm_count = 0usize;
    if let Ok(spec) = std::env::var("AIM_AUDIENCE_REALMS") {
        for (aud, realm) in
            parse_audience_realms(&spec).map_err(|e| anyhow!("AIM_AUDIENCE_REALMS: {e}"))?
        {
            broker_config = broker_config.with_audience_realm(aud, realm);
            audience_realm_count += 1;
        }
    }

    let idempotency = build_idempotency_store().await?;
    let may_act = build_may_act_checker().await?;

    let broker = Arc::new(Broker::new(signer, verifier, idempotency, may_act, broker_config));

    if extra_issuer_count == 0 {
        warn!(
            "AIM_TRUSTED_ISSUERS unset — the broker trusts only AIM's own \
             issuer; human→agent exchanges (peer-IdP subjects) will be \
             rejected. Set AIM_TRUSTED_ISSUERS for production."
        );
    }
    if audience_realm_count == 0 {
        warn!(
            "AIM_AUDIENCE_REALMS unset — no audience is realm-mapped, so the \
             cross-realm gate never fires. Set AIM_AUDIENCE_REALMS for \
             operator/customer surfaces."
        );
    }

    // ── Rate limiter ────────────────────────────────────────────────
    let oauth_rate_per_min: u32 = std::env::var("AIM_OAUTH_RATE_PER_MIN")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_OAUTH_RATE_PER_MIN);

    // ── Serve ───────────────────────────────────────────────────────
    let state = AppState {
        issuer: issuer.clone(),
        attestor: attestor.clone(),
        key_store: key_store.clone(),
        broker: broker.clone(),
        issuer_url: issuer_url.clone(),
        rate_limiter: Arc::new(OAuthRateLimiter::new(oauth_rate_per_min)),
    };
    let mut app = build_router(state);
    if let Some(path) = std::env::var_os("AIM_BROWSER_OIDC_TRUST_FILE") {
        let bytes = std::fs::read(path).context("reading browser OIDC trust configuration")?;
        let oidc = aim_server::browser_oidc::BrowserOidc::from_json(&bytes)
            .map_err(|error| anyhow!("AIM_BROWSER_OIDC_TRUST_FILE: {error}"))?;
        app = app.layer(axum::Extension(Arc::new(oidc)));
    }

    // ── Operator console (optional) ─────────────────────────────────
    #[cfg(feature = "webui")]
    let app = {
        let webui_trusted_issuers: Vec<(String, Realm, String)> =
            std::env::var("AIM_TRUSTED_ISSUERS")
                .ok()
                .map(|s| parse_trusted_issuers(&s).unwrap_or_default())
                .unwrap_or_default();
        let webui_audience_realms: Vec<(String, Realm)> = std::env::var("AIM_AUDIENCE_REALMS")
            .ok()
            .map(|s| parse_audience_realms(&s).unwrap_or_default())
            .unwrap_or_default();
        let may_act_backend = if cfg!(feature = "spicedb")
            && std::env::var("AIM_SPICEDB_ENDPOINT").is_ok()
            && std::env::var("AIM_SPICEDB_PSK").is_ok()
        {
            "SpiceDB (enforcing)".to_string()
        } else {
            "AllowAll (dev only)".to_string()
        };
        let idempotency_backend = if cfg!(feature = "postgres")
            && std::env::var("AIM_DATABASE_URL").is_ok()
        {
            "Postgres".to_string()
        } else {
            "in-memory".to_string()
        };
        let rotation_enabled = std::env::var("AIM_WEBUI_KEY_ROTATION")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let webui_state = aim_webui::WebUiState {
            issuer,
            attestor,
            key_store,
            broker,
            issuer_url: issuer_url.clone(),
            may_act_backend,
            idempotency_backend,
            oauth_rate_per_min,
            trusted_issuers: webui_trusted_issuers,
            audience_realms: webui_audience_realms,
            key_store_path: Some(std::path::PathBuf::from(&key_dir)),
            rotation_enabled,
        };
        app.merge(aim_webui::build_webui_router().with_state(webui_state))
    };

    info!(
        ?addr,
        %issuer_url,
        trusted_issuers = extra_issuer_count + 1,
        audience_realms = audience_realm_count,
        oauth_rate_per_min,
        webui = cfg!(feature = "webui"),
        "aim-server starting"
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

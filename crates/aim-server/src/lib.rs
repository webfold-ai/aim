//! `aim-server` library surface — the axum `Router` and its handlers.
//!
//! The binary (`main.rs`) wires config + a `TcpListener` around
//! [`build_router`]. Tests exercise the router directly via
//! `tower::ServiceExt::oneshot`.
//!
//! ## Routes
//!
//! | Method | Path | Auth | Notes |
//! |---|---|---|---|
//! | GET  | `/healthz` | none | liveness — the process is up |
//! | GET  | `/readyz` | none | readiness — dependencies are usable |
//! | GET  | `/.well-known/openid-configuration` | none | RFC 8414 discovery |
//! | GET  | `/.well-known/jwks.json` | none | public keyset (RFC 7517) |
//! | POST | `/agents/{id}/tokens` | caller headers | mint agent token; mesh-only |
//! | POST | `/oauth/token` | subject/actor tokens | RFC 8693 token-exchange grant |
//! | POST | `/verify` | the token being checked | convenience: verify a token, return its `Principal` |
//!
//! ## Phase 2 caller authentication
//!
//! The issuance route reads `X-Caller-Realm` + `X-Caller-Id` headers
//! and runs them through the [`aim_issuer::Attestor`]. **A later
//! release replaces this with bearer-JWT verification.** Until then
//! the route's safety rests on the deployment topology: it is
//! mesh-only, so only operator workstations can reach it. The
//! `X-Caller-*` headers carry no authority on a public network —
//! which is why this route must never be publicly exposed.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

pub mod browser_oidc;

use aim_broker::{Broker, BrokerError, ExchangeRequest};
use aim_core::{DelegationStep, KeyStore, Realm};
use aim_issuer::{
    AgentIssueRequest, AgentIssuer, AttestError, Attestor, CallerPrincipal, IssueError,
    MayActPrincipal,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Form, Json, Router,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Default `POST /oauth/token` rate ceiling per source IP per minute.
pub const DEFAULT_OAUTH_RATE_PER_MIN: u32 = 60;

/// Fixed-window, per-source-IP rate limiter for `POST /oauth/token`.
///
/// One bucket per IP key (the first `X-Forwarded-For` hop, or
/// `X-Real-IP`, or `"unknown"` when neither is set — AIM is
/// Cloudflare/mesh-fronted, so the proxy always sets `X-Forwarded-For`
/// in production; an absent header means the request did not come
/// through the proxy and shares one bucket).
///
/// v0.1.0 keeps it deliberately simple: a `Mutex<HashMap>` with a
/// 60-second fixed window and no background eviction (the map grows
/// with distinct IPs, which is bounded in practice; a periodic prune
/// can be added later).
pub struct OAuthRateLimiter {
    per_minute: u32,
    buckets: Mutex<HashMap<String, (u32, Instant)>>,
}

const WINDOW: Duration = Duration::from_secs(60);

/// Outcome of a rate-limit check.
pub enum RateCheck {
    Allowed,
    Limited { retry_after_secs: u64 },
}

impl OAuthRateLimiter {
    #[must_use]
    pub fn new(per_minute: u32) -> Self {
        Self {
            per_minute,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Record a request from `ip_key` and decide whether it's allowed.
    #[must_use]
    pub fn check(&self, ip_key: &str) -> RateCheck {
        let now = Instant::now();
        let mut guard = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = guard.entry(ip_key.to_string()).or_insert((0, now));
        let (count, window_start) = entry;
        if now.duration_since(*window_start) >= WINDOW {
            // New window.
            *count = 1;
            *window_start = now;
            return RateCheck::Allowed;
        }
        if *count >= self.per_minute {
            let elapsed = now.duration_since(*window_start);
            let retry_after_secs = WINDOW.saturating_sub(elapsed).as_secs().max(1);
            return RateCheck::Limited { retry_after_secs };
        }
        *count += 1;
        RateCheck::Allowed
    }
}

/// Shared server state.
#[derive(Clone)]
pub struct AppState {
    pub issuer: Arc<dyn AgentIssuer>,
    pub attestor: Arc<dyn Attestor>,
    pub key_store: Arc<dyn KeyStore>,
    pub broker: Arc<Broker>,
    /// AIM's own issuer URL — used to build the absolute URLs in the
    /// OIDC discovery document (`jwks_uri`, `token_endpoint`).
    pub issuer_url: String,
    pub rate_limiter: Arc<OAuthRateLimiter>,
}

/// Build the axum router for the given state.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/.well-known/openid-configuration", get(oidc_discovery))
        .route("/.well-known/jwks.json", get(jwks))
        .route("/agents/{id}/tokens", post(issue_agent_token))
        .route("/oauth/token", post(oauth_token))
        .route("/verify", post(verify_token))
        .with_state(state)
}

async fn healthz() -> &'static str {
    "ok\n"
}

#[derive(Serialize)]
struct ReadyBody {
    ready: bool,
    key_store: &'static str,
    db: &'static str,
}

#[derive(Serialize)]
struct NotReadyBody<'a> {
    ready: bool,
    component: &'a str,
    error: String,
}

/// Readiness probe — checks the dependencies needed to serve traffic.
/// `/healthz` stays liveness-only (the process is up); `/readyz`
/// answers "can this instance actually do work right now".
async fn readyz(State(state): State<AppState>) -> Response {
    // Key store must produce an active signing key.
    if let Err(e) = state.key_store.active_kid().await {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(NotReadyBody {
                ready: false,
                component: "key_store",
                error: e.to_string(),
            }),
        )
            .into_response();
    }
    // DB readiness is a stub until Postgres lands (Phase 5b — the
    // Postgres-backed IdempotencyStore + audit sink).
    (
        StatusCode::OK,
        Json(ReadyBody {
            ready: true,
            key_store: "ok",
            db: "ok (stub — Postgres not yet wired)",
        }),
    )
        .into_response()
}

#[derive(Serialize)]
struct OidcDiscovery {
    issuer: String,
    jwks_uri: String,
    token_endpoint: String,
    grant_types_supported: Vec<&'static str>,
    token_endpoint_auth_methods_supported: Vec<&'static str>,
    response_types_supported: Vec<&'static str>,
    subject_types_supported: Vec<&'static str>,
    id_token_signing_alg_values_supported: Vec<&'static str>,
    token_endpoint_auth_signing_alg_values_supported: Vec<&'static str>,
}

/// RFC 8414 OIDC/OAuth discovery document. Clients fetch this to find
/// the JWKS endpoint and confirm AIM speaks the token-exchange grant.
async fn oidc_discovery(State(state): State<AppState>) -> Response {
    let base = state.issuer_url.trim_end_matches('/');
    let doc = OidcDiscovery {
        issuer: base.to_string(),
        jwks_uri: format!("{base}/.well-known/jwks.json"),
        token_endpoint: format!("{base}/oauth/token"),
        grant_types_supported: vec![aim_broker::TOKEN_EXCHANGE_GRANT],
        // The token endpoint is mesh-fronted; clients authenticate
        // via the subject/actor tokens themselves, not a client secret.
        token_endpoint_auth_methods_supported: vec!["none"],
        response_types_supported: vec!["token"],
        subject_types_supported: vec!["public"],
        id_token_signing_alg_values_supported: vec!["ES256"],
        token_endpoint_auth_signing_alg_values_supported: vec!["ES256"],
    };
    (
        StatusCode::OK,
        [("cache-control", "public, max-age=600")],
        Json(doc),
    )
        .into_response()
}

async fn jwks(State(state): State<AppState>) -> Response {
    match state.key_store.jwks().await {
        Ok(jwks) => (
            StatusCode::OK,
            [("cache-control", "public, max-age=600")],
            Json(jwks),
        )
            .into_response(),
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            &e.to_string(),
        ),
    }
}

// ───────────────────────── /agents/{id}/tokens ─────────────────────

#[derive(Debug, Deserialize)]
struct IssueAgentBody {
    /// Audience(s) the token is bound to. Required, non-empty.
    aud: Vec<String>,
    /// Optional scope string (space-delimited per OAuth 2.0 §3.3).
    #[serde(default)]
    scope: Option<String>,
    /// Requested TTL in seconds. Capped by the issuer.
    #[serde(default = "default_ttl_secs")]
    ttl_secs: u64,
    /// Optional `may_act` pre-authorisation.
    #[serde(default)]
    may_act: Option<MayActBody>,
}

#[derive(Debug, Deserialize)]
struct MayActBody {
    sub: String,
    #[serde(default)]
    iss: Option<String>,
}

const fn default_ttl_secs() -> u64 {
    300
}

#[derive(Debug, Serialize)]
struct IssueAgentResponse {
    jwt: String,
    kid: String,
    jti: String,
    expires_at_unix: u64,
}

async fn issue_agent_token(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<IssueAgentBody>,
) -> Response {
    // 1. Extract caller from mesh-local headers (Phase 2 shortcut).
    let caller = match caller_from_headers(&headers) {
        Ok(c) => c,
        Err(msg) => return error_response(StatusCode::BAD_REQUEST, "invalid_request", msg),
    };

    // 2. Attest the caller.
    if let Err(e) = state.attestor.attest(&caller).await {
        let (code, kind) = match e {
            AttestError::NotPermittedRealm(_) => (StatusCode::FORBIDDEN, "forbidden"),
            AttestError::Rejected(_) => (StatusCode::FORBIDDEN, "attestation_rejected"),
        };
        return error_response(code, kind, &e.to_string());
    }

    // 3. Build the issuance request. The {id} path segment is the
    //    SPIFFE id's last component; we expect the agent_id to already
    //    be a full SPIFFE URI or a bare id we prefix. Phase 2: accept
    //    a full `spiffe://...` URI verbatim; reject anything else
    //    (the issuer also re-checks).
    let spiffe_id = if agent_id.starts_with("spiffe://") {
        agent_id
    } else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "agent id must be a spiffe:// URI",
        );
    };
    let req = AgentIssueRequest {
        spiffe_id,
        aud: body.aud,
        scope: body.scope,
        ttl: Duration::from_secs(body.ttl_secs),
        may_act: body.may_act.map(|m| MayActPrincipal {
            sub: m.sub,
            iss: m.iss,
        }),
    };

    // 4. Issue.
    match state.issuer.issue(req).await {
        Ok(resp) => (
            StatusCode::OK,
            Json(IssueAgentResponse {
                jwt: resp.jwt,
                kid: resp.kid,
                jti: resp.jti,
                expires_at_unix: resp.expires_at_unix,
            }),
        )
            .into_response(),
        Err(IssueError::InvalidRequest(msg)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_request", msg)
        }
        Err(IssueError::Policy(msg)) => {
            error_response(StatusCode::UNPROCESSABLE_ENTITY, "policy_violation", &msg)
        }
        Err(IssueError::Core(e)) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            &e.to_string(),
        ),
    }
}

// ───────────────────────── /oauth/token ────────────────────────────

/// RFC 8693 token-exchange request, as it arrives in an
/// `application/x-www-form-urlencoded` body.
///
/// **Phase 3 shortcut**: `audience` and `resource` arrive as single
/// comma-separated fields, not RFC-8693-style repeated parameters.
/// Audience/resource values are URLs (commas would be percent-encoded
/// as `%2C` if present in a value), so splitting on `,` is safe.
/// Phase 5's deploy-recipe work can add proper repeated-parameter
/// parsing if a real client needs it.
#[derive(Debug, Deserialize)]
struct OAuthTokenForm {
    grant_type: String,
    subject_token: String,
    subject_token_type: String,
    #[serde(default)]
    actor_token: Option<String>,
    #[serde(default)]
    actor_token_type: Option<String>,
    /// Comma-separated audience identifier(s). Required, non-empty.
    audience: String,
    #[serde(default)]
    resource: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    requested_token_type: Option<String>,
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// Derive a rate-limit bucket key from proxy headers. AIM is
/// Cloudflare/mesh-fronted, so `X-Forwarded-For` (first hop) is the
/// real client IP in production; `X-Real-IP` is the fallback;
/// `"unknown"` (one shared bucket) when neither is present — which
/// only happens for requests that didn't traverse the proxy.
fn client_ip_key(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next() {
            let ip = first.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }
    if let Some(rip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let ip = rip.trim();
        if !ip.is_empty() {
            return ip.to_string();
        }
    }
    "unknown".to_string()
}

async fn oauth_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<OAuthTokenForm>,
) -> Response {
    // Rate limit per source IP before doing any crypto / DB work.
    let ip_key = client_ip_key(&headers);
    if let RateCheck::Limited { retry_after_secs } = state.rate_limiter.check(&ip_key) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", retry_after_secs.to_string())],
            Json(ErrorBody {
                error: "slow_down",
                error_description: "rate limit exceeded; retry after the window resets",
            }),
        )
            .into_response();
    }

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok());

    let req = ExchangeRequest {
        grant_type: form.grant_type,
        subject_token: form.subject_token,
        subject_token_type: form.subject_token_type,
        actor_token: form.actor_token,
        actor_token_type: form.actor_token_type,
        audience: split_csv(&form.audience),
        resource: form.resource,
        scope: form.scope,
        requested_token_type: form.requested_token_type,
    };

    match state.broker.exchange(&req, idempotency_key).await {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(e) => {
            let status =
                StatusCode::from_u16(e.http_status()).unwrap_or(StatusCode::BAD_REQUEST);
            error_response(status, e.oauth_error_code(), &broker_error_desc(&e))
        }
    }
}

/// A description string for a `BrokerError` suitable for the
/// `error_description` field — the `Display` impl, but with the
/// `error`-code prefix (`invalid_target: …`) stripped so we don't
/// duplicate it.
fn broker_error_desc(e: &BrokerError) -> String {
    let s = e.to_string();
    s.split_once(": ").map_or(s.clone(), |(_, rest)| rest.to_string())
}

// ───────────────────────────── /verify ─────────────────────────────

#[derive(Debug, Deserialize)]
struct VerifyBody {
    token: String,
    expected_audience: String,
}

/// The resolved `Principal` shape returned by `POST /verify`.
/// `realm` serializes as the `PascalCase` variant name; each
/// `delegation_chain` entry is `{principal_id, realm, issued_at_unix}`
/// oldest → newest (the first entry is the top-level subject).
#[derive(Serialize)]
struct PrincipalView {
    id: String,
    realm: Realm,
    delegation_chain: Vec<DelegationStep>,
    scopes: Vec<String>,
}

#[derive(Serialize)]
struct VerifyOk {
    valid: bool, // always true on this path
    principal: PrincipalView,
}

#[derive(Serialize)]
struct VerifyFail<'a> {
    valid: bool, // always false on this path
    error: &'a str,
    error_description: String,
}

/// `POST /verify` — a convenience endpoint for clients without a JWT
/// verifier library. Verifies `token` against the trusted issuers and
/// confirms `expected_audience` is in its `aud`. Following the OAuth
/// token-introspection convention (RFC 7662), a *bad token* is still
/// HTTP 200 with `{"valid": false, ...}` — the verify *request*
/// succeeded; the *token* didn't. A malformed *request body* gets a
/// 400 from axum's `Json` extractor.
async fn verify_token(
    State(state): State<AppState>,
    browser_oidc: Option<Extension<Arc<browser_oidc::BrowserOidc>>>,
    headers: HeaderMap,
    Json(body): Json<VerifyBody>,
) -> Response {
    // Rate-limit the same as /oauth/token (shared per-IP budget).
    let ip_key = client_ip_key(&headers);
    if let RateCheck::Limited { retry_after_secs } = state.rate_limiter.check(&ip_key) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", retry_after_secs.to_string())],
            Json(ErrorBody {
                error: "slow_down",
                error_description: "rate limit exceeded; retry after the window resets",
            }),
        )
            .into_response();
    }

    if let Some(Extension(oidc)) = browser_oidc {
        if browser_oidc::BrowserOidc::applies(&body.token) {
            return match oidc.verify(&body.token, &body.expected_audience) {
                Some((id, issued_at_unix)) => Json(VerifyOk {
                    valid: true,
                    principal: PrincipalView {
                        id: id.clone(),
                        realm: Realm::Customer,
                        delegation_chain: vec![DelegationStep {
                            principal_id: id,
                            realm: Realm::Customer,
                            issued_at_unix,
                        }],
                        scopes: Vec::new(),
                    },
                })
                .into_response(),
                None => Json(VerifyFail {
                    valid: false,
                    error: "invalid_token",
                    error_description: "browser ID token rejected".into(),
                })
                .into_response(),
            };
        }
    }

    match state.broker.verify(&body.token, &body.expected_audience).await {
        Ok(resolved) => {
            // Compute scopes before moving fields out of `resolved`.
            let scopes = resolved.scopes();
            (
                StatusCode::OK,
                Json(VerifyOk {
                    valid: true,
                    principal: PrincipalView {
                        id: resolved.id,
                        realm: resolved.realm,
                        delegation_chain: resolved.delegation_chain,
                        scopes,
                    },
                }),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::OK,
            Json(VerifyFail {
                valid: false,
                error: e.wire_code(),
                error_description: e.to_string(),
            }),
        )
            .into_response(),
    }
}

fn caller_from_headers(headers: &HeaderMap) -> Result<CallerPrincipal, &'static str> {
    let realm_str = headers
        .get("x-caller-realm")
        .and_then(|v| v.to_str().ok())
        .ok_or("missing X-Caller-Realm header")?;
    let id = headers
        .get("x-caller-id")
        .and_then(|v| v.to_str().ok())
        .ok_or("missing X-Caller-Id header")?
        .to_string();
    let realm = match realm_str {
        "Customer" => aim_core::Realm::Customer,
        "Operator" => aim_core::Realm::Operator,
        "Agent" => aim_core::Realm::Agent,
        "Anonymous" => aim_core::Realm::Anonymous,
        _ => return Err("X-Caller-Realm must be one of Customer|Operator|Agent|Anonymous"),
    };
    Ok(CallerPrincipal { id, realm })
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    error: &'a str,
    error_description: &'a str,
}

fn error_response(code: StatusCode, kind: &str, desc: &str) -> Response {
    (
        code,
        Json(ErrorBody {
            error: kind,
            error_description: desc,
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_broker::{
        AllowAllMayActChecker, BrokerConfig, InMemoryVerifier, IssuerConfig, JWT_TOKEN_TYPE,
        TOKEN_EXCHANGE_GRANT,
    };
    use aim_core::{Claims, FileKeyStore, InMemoryIdempotency, JwtSigner, Realm};
    use p256::elliptic_curve::Generate;
    use aim_issuer::{DefaultIssuer, StubAttestor};
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;
    use std::time::Duration;
    use tower::ServiceExt as _;

    const AIM_ISS: &str = "https://aim.example";
    const LOGTO_ISS: &str = "https://logto.example";
    const GATEWAY_AUD: &str = "https://gateway.example";

    /// Returns (state, AIM public-key PEM, AIM signer). The signer is
    /// handed back so tests can mint subject/actor tokens with the
    /// same key the broker's verifier trusts.
    /// Build a test `AppState` with a configurable `/oauth/token` rate
    /// ceiling. Most tests want it effectively unlimited; the
    /// rate-limit test passes a small value.
    fn build_test_state(oauth_rate_per_min: u32) -> (AppState, String, Arc<JwtSigner>) {
        let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        let sk = SecretKey::generate();
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        std::fs::write(dir.path().join("k.active.pem"), priv_pem).unwrap();
        let key_store: Arc<dyn KeyStore> = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(key_store.clone()));
        let issuer: Arc<dyn AgentIssuer> = Arc::new(DefaultIssuer::new(signer.clone(), AIM_ISS));
        let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);

        // Broker: verifier trusts AIM (agents) + a peer customer-realm
        // IdP (the LOGTO_ISS hostname is illustrative — any conformant
        // OIDC IdP can be slotted in via AIM_TRUSTED_ISSUERS in prod),
        // both signed with the same test key.
        let verifier = Arc::new(InMemoryVerifier::new(vec![
            IssuerConfig::from_ec_pem(AIM_ISS, Realm::Agent, pub_pem.as_bytes()).unwrap(),
            IssuerConfig::from_ec_pem(LOGTO_ISS, Realm::Customer, pub_pem.as_bytes()).unwrap(),
        ]));
        let broker = Arc::new(Broker::new(
            signer.clone(),
            verifier,
            Arc::new(InMemoryIdempotency::new()),
            Arc::new(AllowAllMayActChecker),
            BrokerConfig::new(AIM_ISS),
        ));

        (
            AppState {
                issuer,
                attestor,
                key_store,
                broker,
                issuer_url: AIM_ISS.to_string(),
                rate_limiter: Arc::new(OAuthRateLimiter::new(oauth_rate_per_min)),
            },
            pub_pem,
            signer,
        )
    }

    /// Returns (state, AIM public-key PEM, AIM signer) with an
    /// effectively-unlimited `/oauth/token` rate ceiling.
    fn test_state() -> (AppState, String, Arc<JwtSigner>) {
        build_test_state(10_000)
    }

    /// Convenience: most tests don't need the signer.
    fn test_state_2() -> (AppState, String) {
        let (s, p, _signer) = test_state();
        (s, p)
    }

    async fn sign_token(
        signer: &JwtSigner,
        iss: &str,
        sub: &str,
        aud: &[&str],
        scope: Option<&str>,
    ) -> String {
        let mut c = Claims::new(
            iss.to_string(),
            sub.to_string(),
            aud.iter().map(std::string::ToString::to_string).collect(),
            Duration::from_secs(120),
        )
        .unwrap();
        if let Some(s) = scope {
            c = c.with_scope(s);
        }
        signer.sign(&c).await.unwrap()
    }

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn healthz_ok() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let resp = app
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn jwks_serves_keyset() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let resp = app
            .oneshot(
                Request::get("/.well-known/jwks.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert!(json["keys"].is_array());
        assert_eq!(json["keys"][0]["kty"], "EC");
        assert_eq!(json["keys"][0]["alg"], "ES256");
        assert!(json["keys"][0]["kid"].is_string());
    }

    #[tokio::test]
    async fn issue_returns_jwt_for_operator() {
        let (state, pub_pem) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({
            "aud": ["https://gateway.example"],
            "scope": "hosting.read",
            "ttl_secs": 120
        });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fexample.org%2Fagent%2F01HXX/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:alice")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        let jwt = json["jwt"].as_str().unwrap();
        assert_eq!(jwt.split('.').count(), 3);

        // The header kid matches what /jwks.json would serve.
        let hdr = decode_header(jwt).unwrap();
        assert_eq!(hdr.alg, Algorithm::ES256);
        assert_eq!(hdr.kid.as_deref(), Some(json["kid"].as_str().unwrap()));

        // The token verifies against the public key.
        let dk = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&["https://gateway.example"]);
        v.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(jwt, &dk, &v).unwrap();
        assert_eq!(decoded.claims.sub, "spiffe://example.org/agent/01HXX");
        assert_eq!(decoded.claims.scope.as_deref(), Some("hosting.read"));
    }

    #[tokio::test]
    async fn issue_forbidden_for_customer() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({ "aud": ["https://gateway.example"] });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fx%2Fagent%2F1/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Customer")
                    .header("x-caller-id", "customer:bob")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let json = body_json(resp).await;
        assert_eq!(json["error"], "forbidden");
    }

    #[tokio::test]
    async fn issue_bad_request_missing_caller_headers() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({ "aud": ["https://gateway.example"] });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fx%2Fagent%2F1/tokens")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let json = body_json(resp).await;
        assert_eq!(json["error"], "invalid_request");
    }

    #[tokio::test]
    async fn issue_bad_request_non_spiffe_id() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({ "aud": ["https://gateway.example"] });
        let resp = app
            .oneshot(
                Request::post("/agents/not-a-spiffe-uri/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:alice")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let json = body_json(resp).await;
        assert_eq!(json["error"], "invalid_request");
    }

    #[tokio::test]
    async fn issue_unprocessable_empty_aud() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({ "aud": [] });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fx%2Fagent%2F1/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:alice")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        // The issuer rejects empty aud → InvalidRequest → 400.
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn issue_invalid_realm_header() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let body = serde_json::json!({ "aud": ["https://gateway.example"] });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fx%2Fagent%2F1/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Wizard")
                    .header("x-caller-id", "wizard:gandalf")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn issued_token_verifies_against_served_jwks() {
        // End-to-end: mint a token, fetch /jwks.json, find the key by
        // kid, reconstruct a DecodingKey from the JWK, verify.
        let (state, _) = test_state_2();
        let app = build_router(state);

        // Mint.
        let body = serde_json::json!({ "aud": ["https://gateway.example"], "ttl_secs": 60 });
        let resp = app
            .clone()
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Fx%2Fagent%2F1/tokens")
                    .header("content-type", "application/json")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:alice")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let mint_json = body_json(resp).await;
        let jwt = mint_json["jwt"].as_str().unwrap().to_string();
        let kid = mint_json["kid"].as_str().unwrap().to_string();

        // Fetch JWKS.
        let resp = app
            .oneshot(
                Request::get("/.well-known/jwks.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let jwks_json = body_json(resp).await;
        let jwk = jwks_json["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["kid"] == kid)
            .expect("kid present in jwks");

        // Reconstruct DecodingKey from JWK x/y.
        let x = jwk["x"].as_str().unwrap();
        let y = jwk["y"].as_str().unwrap();
        let dk = DecodingKey::from_ec_components(x, y).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&["https://gateway.example"]);
        v.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(&jwt, &dk, &v).unwrap();
        assert_eq!(decoded.claims.sub, "spiffe://x/agent/1");
    }

    // ───────────────────── /oauth/token route ──────────────────────
    //
    // The exchange *logic* is exhaustively covered in aim-broker's
    // tests (V1–V5 + behaviour). These tests cover the HTTP plumbing:
    // x-www-form-urlencoded parsing, the Idempotency-Key header, and
    // BrokerError → RFC 6749 error-response mapping.

    fn oauth_form(
        grant_type: &str,
        subject_token: &str,
        actor_token: Option<&str>,
        audience: &str,
        scope: Option<&str>,
    ) -> String {
        let mut pairs = vec![
            ("grant_type", grant_type.to_string()),
            ("subject_token", subject_token.to_string()),
            ("subject_token_type", JWT_TOKEN_TYPE.to_string()),
            ("audience", audience.to_string()),
        ];
        if let Some(at) = actor_token {
            pairs.push(("actor_token", at.to_string()));
            pairs.push(("actor_token_type", JWT_TOKEN_TYPE.to_string()));
        }
        if let Some(s) = scope {
            pairs.push(("scope", s.to_string()));
        }
        serde_urlencoded::to_string(pairs).unwrap()
    }

    #[tokio::test]
    async fn oauth_token_happy_path_customer_to_agent() {
        let (state, pub_pem, signer) = test_state();
        let app = build_router(state);
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], Some("hosting.read hosting.write")).await;
        let actor = sign_token(&signer, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, Some(&actor), GATEWAY_AUD, Some("hosting.read"));
        let resp = app
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-http-1")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["issued_token_type"], JWT_TOKEN_TYPE);
        assert_eq!(json["token_type"], "Bearer");
        assert_eq!(json["scope"], "hosting.read"); // attenuated
        let jwt = json["access_token"].as_str().unwrap();
        let hdr = decode_header(jwt).unwrap();
        assert_eq!(hdr.alg, Algorithm::ES256);
        let dk = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&[GATEWAY_AUD]);
        v.set_issuer(&[AIM_ISS]);
        let decoded = decode::<Claims>(jwt, &dk, &v).unwrap();
        assert_eq!(decoded.claims.sub, "customer:alice"); // top-level subject preserved
        assert_eq!(decoded.claims.act.unwrap().current_actor(), "spiffe://x/agent/bot");
    }

    #[tokio::test]
    async fn oauth_token_missing_idempotency_key_400() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let actor = sign_token(&signer, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, Some(&actor), GATEWAY_AUD, None);
        let resp = app
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    // no idempotency-key header
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let json = body_json(resp).await;
        assert_eq!(json["error"], "invalid_request");
    }

    #[tokio::test]
    async fn oauth_token_wrong_grant_type_400_invalid_request() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let form = oauth_form("authorization_code", &subj, None, GATEWAY_AUD, None);
        let resp = app
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-http-2")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body_json(resp).await["error"], "invalid_request");
    }

    #[tokio::test]
    async fn oauth_token_bad_subject_token_400_invalid_grant() {
        let (state, _, _signer) = test_state();
        let app = build_router(state);
        // A subject token from an issuer the verifier doesn't trust.
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, "not.a.real.jwt", None, GATEWAY_AUD, None);
        let resp = app
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-http-3")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body_json(resp).await["error"], "invalid_grant");
    }

    #[tokio::test]
    async fn oauth_token_idempotent_replay_returns_cached() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let actor = sign_token(&signer, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, Some(&actor), GATEWAY_AUD, None);

        let first = app
            .clone()
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-http-replay")
                    .body(Body::from(form.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let first_json = body_json(first).await;

        let second = app
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-http-replay")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        let second_json = body_json(second).await;
        assert_eq!(first_json, second_json);
    }

    // ─────────────── /readyz + OIDC discovery ──────────────────────

    #[tokio::test]
    async fn readyz_ok_when_key_store_healthy() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let resp = app
            .oneshot(Request::get("/readyz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["ready"], true);
        assert_eq!(json["key_store"], "ok");
    }

    #[tokio::test]
    async fn oidc_discovery_advertises_token_exchange_and_es256() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let resp = app
            .oneshot(
                Request::get("/.well-known/openid-configuration")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["issuer"], AIM_ISS);
        assert_eq!(json["jwks_uri"], format!("{AIM_ISS}/.well-known/jwks.json"));
        assert_eq!(json["token_endpoint"], format!("{AIM_ISS}/oauth/token"));
        let grants = json["grant_types_supported"].as_array().unwrap();
        assert!(grants.iter().any(|g| g == TOKEN_EXCHANGE_GRANT));
        let algs = json["id_token_signing_alg_values_supported"]
            .as_array()
            .unwrap();
        assert!(algs.iter().any(|a| a == "ES256"));
    }

    #[tokio::test]
    async fn discovery_jwks_uri_actually_resolves() {
        // The jwks_uri the discovery doc advertises must serve a
        // keyset whose kid matches what /oauth/token mints with.
        let (state, _, signer) = test_state();
        let app = build_router(state);

        // Mint a token to learn the kid.
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let actor = sign_token(&signer, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, Some(&actor), GATEWAY_AUD, None);
        let resp = app
            .clone()
            .oneshot(
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("idempotency-key", "idem-discovery")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await
            .unwrap();
        let jwt = body_json(resp).await["access_token"].as_str().unwrap().to_string();
        let kid = decode_header(&jwt).unwrap().kid.unwrap();

        // The discovery doc's jwks_uri path (we know it's a relative
        // path under the same host) → fetch it.
        let resp = app
            .oneshot(
                Request::get("/.well-known/jwks.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let jwks = body_json(resp).await;
        assert!(jwks["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k["kid"] == kid));
    }

    // ─────────────────── /oauth/token rate limiting ────────────────

    async fn post_oauth(app: &Router, form: &str, idem: &str, xff: Option<&str>) -> Response {
        let mut req = Request::post("/oauth/token")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("idempotency-key", idem);
        if let Some(ip) = xff {
            req = req.header("x-forwarded-for", ip);
        }
        app.clone().oneshot(req.body(Body::from(form.to_string())).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn oauth_token_rate_limit_429_after_ceiling() {
        let (state, _, signer) = build_test_state(2); // 2 requests/min/IP
        let app = build_router(state);
        // No actor token: a customer subject re-scoping its own token
        // to a generic audience. Avoids the actor-jti replay check so
        // we can fire the same request repeatedly.
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, None, GATEWAY_AUD, None);

        let r1 = post_oauth(&app, &form, "rl-1", Some("203.0.113.7")).await;
        assert_eq!(r1.status(), StatusCode::OK);
        let r2 = post_oauth(&app, &form, "rl-2", Some("203.0.113.7")).await;
        assert_eq!(r2.status(), StatusCode::OK);
        // 3rd from the same IP: 429.
        let r3 = post_oauth(&app, &form, "rl-3", Some("203.0.113.7")).await;
        assert_eq!(r3.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(r3.headers().get("retry-after").is_some());
        let json = body_json(r3).await;
        assert_eq!(json["error"], "slow_down");
    }

    #[tokio::test]
    async fn oauth_token_rate_limit_buckets_are_per_ip() {
        let (state, _, signer) = build_test_state(1); // 1 request/min/IP
        let app = build_router(state);
        let subj = sign_token(&signer, LOGTO_ISS, "customer:alice", &[AIM_ISS], None).await;
        let form = oauth_form(TOKEN_EXCHANGE_GRANT, &subj, None, GATEWAY_AUD, None);

        // IP A: first request ok, second 429.
        assert_eq!(post_oauth(&app, &form, "a1", Some("198.51.100.1")).await.status(), StatusCode::OK);
        assert_eq!(post_oauth(&app, &form, "a2", Some("198.51.100.1")).await.status(), StatusCode::TOO_MANY_REQUESTS);
        // IP B: still has its own fresh bucket.
        assert_eq!(post_oauth(&app, &form, "b1", Some("198.51.100.2")).await.status(), StatusCode::OK);
    }

    #[test]
    fn rate_limiter_resets_after_window_for_new_window() {
        // White-box: a fresh limiter allows up to `per_minute` then
        // limits. (We can't fast-forward the 60s window in a unit test
        // without injecting a clock, so this just checks the ceiling
        // behaviour within one window.)
        let rl = OAuthRateLimiter::new(3);
        assert!(matches!(rl.check("ip"), RateCheck::Allowed));
        assert!(matches!(rl.check("ip"), RateCheck::Allowed));
        assert!(matches!(rl.check("ip"), RateCheck::Allowed));
        assert!(matches!(rl.check("ip"), RateCheck::Limited { .. }));
        // A different key is independent.
        assert!(matches!(rl.check("other-ip"), RateCheck::Allowed));
    }

    // ───────────────────────── POST /verify ────────────────────────
    //
    // The verification *logic* (error codes, realm-from-issuer, etc.)
    // is covered in aim-broker's verify.rs tests. These cover the HTTP
    // shape: the {valid, principal{...}} success body, the
    // introspection-style {valid:false, error, error_description}
    // body for a bad token (still HTTP 200), and the route wiring.

    async fn post_verify(app: &Router, token: &str, expected_audience: &str) -> Response {
        let body = serde_json::json!({ "token": token, "expected_audience": expected_audience });
        app.clone()
            .oneshot(
                Request::post("/verify")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn verify_valid_agent_token() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let jwt = sign_token(&signer, AIM_ISS, "spiffe://x/agent/1", &[GATEWAY_AUD], Some("hosting.read hosting.write")).await;
        let resp = post_verify(&app, &jwt, GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], true);
        assert_eq!(json["principal"]["id"], "spiffe://x/agent/1");
        assert_eq!(json["principal"]["realm"], "Agent");
        assert_eq!(json["principal"]["scopes"], serde_json::json!(["hosting.read", "hosting.write"]));
        // delegation_chain = [the subject], since this token has no act chain.
        let dc = json["principal"]["delegation_chain"].as_array().unwrap();
        assert_eq!(dc.len(), 1);
        assert_eq!(dc[0]["principal_id"], "spiffe://x/agent/1");
        assert_eq!(dc[0]["realm"], "Agent");
    }

    #[tokio::test]
    async fn verify_valid_customer_token_realm_from_issuer() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let jwt = sign_token(&signer, LOGTO_ISS, "customer:alice", &[GATEWAY_AUD], None).await;
        let resp = post_verify(&app, &jwt, GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], true);
        assert_eq!(json["principal"]["realm"], "Customer"); // from the issuer config, not the token
        assert_eq!(json["principal"]["scopes"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn verify_audience_mismatch() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let jwt = sign_token(&signer, AIM_ISS, "spiffe://x/agent/1", &[GATEWAY_AUD], None).await;
        // Ask for a different audience than the token carries.
        let resp = post_verify(&app, &jwt, "https://other.example").await;
        assert_eq!(resp.status(), StatusCode::OK); // introspection convention
        let json = body_json(resp).await;
        assert_eq!(json["valid"], false);
        assert_eq!(json["error"], "audience_mismatch");
    }

    #[tokio::test]
    async fn verify_unknown_issuer() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        // Sign with the trusted key but claim an untrusted iss.
        let jwt = sign_token(&signer, "https://evil.example", "spiffe://x/agent/1", &[GATEWAY_AUD], None).await;
        let resp = post_verify(&app, &jwt, GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], false);
        assert_eq!(json["error"], "issuer_mismatch");
    }

    #[tokio::test]
    async fn verify_expired_token() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        let mut claims = Claims::new(
            AIM_ISS.to_string(),
            "spiffe://x/agent/1".to_string(),
            vec![GATEWAY_AUD.to_string()],
            Duration::from_secs(60),
        )
        .unwrap();
        claims.iat -= 1000;
        claims.exp -= 1000; // both in the past; exp > iat still holds so sign() accepts it
        let jwt = signer.sign(&claims).await.unwrap();
        let resp = post_verify(&app, &jwt, GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], false);
        assert_eq!(json["error"], "expired");
    }

    #[tokio::test]
    async fn verify_garbage_token() {
        let (state, _) = test_state_2();
        let app = build_router(state);
        let resp = post_verify(&app, "not.a.real.jwt", GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], false);
        assert_eq!(json["error"], "unsupported_format");
    }

    #[tokio::test]
    async fn verify_composite_token_builds_delegation_chain() {
        let (state, _, signer) = test_state();
        let app = build_router(state);
        // A composite-shaped token: subject = customer, act chain =
        // [root agent, leaf agent]. (The test rig's verifier maps
        // AIM_ISS → Realm::Agent, so the subject's resolved realm here
        // is Agent — fine for exercising the chain shape; realm-per-
        // issuer is covered by the customer-token test above.)
        let mut claims = Claims::new(
            AIM_ISS.to_string(),
            "customer:alice".to_string(),
            vec![GATEWAY_AUD.to_string()],
            Duration::from_secs(60),
        )
        .unwrap()
        .with_act(
            aim_core::ActChain::leaf_with_iss("spiffe://x/agent/root", AIM_ISS)
                .push_actor("spiffe://x/agent/leaf", Some(AIM_ISS.to_string())),
        );
        let _ = &mut claims;
        let jwt = signer.sign(&claims).await.unwrap();
        let resp = post_verify(&app, &jwt, GATEWAY_AUD).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json = body_json(resp).await;
        assert_eq!(json["valid"], true);
        let dc = json["principal"]["delegation_chain"].as_array().unwrap();
        assert_eq!(dc.len(), 3);
        assert_eq!(dc[0]["principal_id"], "customer:alice");
        assert_eq!(dc[1]["principal_id"], "spiffe://x/agent/root");
        assert_eq!(dc[1]["realm"], "Agent");
        assert_eq!(dc[2]["principal_id"], "spiffe://x/agent/leaf");
        assert_eq!(dc[2]["realm"], "Agent");
    }
}

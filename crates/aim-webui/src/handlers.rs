//! Route handlers for the operator console.
//!
//! These wrap the same primitives `aim-server` uses (`KeyStore`,
//! `Broker`, `AgentIssuer`, `Attestor`) and render HTML via `views`.
//! The playground forms POST as form-urlencoded and the handlers
//! delegate to the underlying typed APIs, then render the response.
//!
//! Authentication: every route checks for `X-Caller-Realm: Operator`.
//! Mesh-level mTLS is the actual auth boundary; the header is what
//! the fronting proxy injects after it has verified the operator.

use crate::assets::Assets;
use crate::views::{self, AudienceRealmRow, ConfigViewData, DashboardData, DecodedToken,
    KeysViewData, Page, TrustedIssuerRow};

use aim_broker::{Broker, BrokerError, ExchangeRequest, JWT_TOKEN_TYPE, TOKEN_EXCHANGE_GRANT};
use aim_core::{ActChain, DelegationStep, KeyStore, Realm};
use aim_issuer::{AgentIssueRequest, AgentIssuer, Attestor, CallerPrincipal, IssueError};
use axum::extract::{Path as AxPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use maud::Markup;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

// ──────────────────────── shared state ─────────────────────────────

/// Shared dependencies the operator console needs. Wired by
/// `aim-server`'s binary — see `crates/aim-server/src/main.rs`.
#[derive(Clone)]
pub struct WebUiState {
    pub issuer: Arc<dyn AgentIssuer>,
    pub attestor: Arc<dyn Attestor>,
    pub key_store: Arc<dyn KeyStore>,
    pub broker: Arc<Broker>,
    pub issuer_url: String,
    pub may_act_backend: String,
    pub idempotency_backend: String,
    pub oauth_rate_per_min: u32,
    pub trusted_issuers: Vec<(String, Realm, String)>,
    pub audience_realms: Vec<(String, Realm)>,
    pub key_store_path: Option<std::path::PathBuf>,
    pub rotation_enabled: bool,
}

// ───────────────────────────── auth ────────────────────────────────

/// Reject anything that isn't an `Operator` mesh caller. Returns the
/// resolved [`CallerPrincipal`] on success so handlers that issue
/// tokens can pass it through to the [`Attestor`].
#[allow(clippy::result_large_err)] // Response is the 403 page; small price.
fn require_operator(headers: &HeaderMap) -> Result<CallerPrincipal, Response> {
    let realm = headers
        .get("x-caller-realm")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let id = headers
        .get("x-caller-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if realm != "Operator" || id.is_empty() {
        let body = views::page(
            Page::Dashboard,
            maud::html! {
                .notice.err {
                    "403 — operator-realm caller required. Set "
                    code { "X-Caller-Realm: Operator" } " and " code { "X-Caller-Id: <id>" }
                    " (the deploy proxy normally injects these)."
                }
            },
        );
        return Err((StatusCode::FORBIDDEN, Html(body.into_string())).into_response());
    }
    Ok(CallerPrincipal {
        id: id.to_string(),
        realm: Realm::Operator,
    })
}

fn render(active: Page, body: Markup) -> Response {
    Html(views::page(active, body).into_string()).into_response()
}

// ───────────────────────── dashboard ───────────────────────────────

pub async fn dashboard(State(s): State<WebUiState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    let jwks = match s.key_store.jwks().await {
        Ok(j) => j,
        Err(e) => return error_page(Page::Dashboard, &format!("key store error: {e}")),
    };
    let active_kid = match s.key_store.active_kid().await {
        Ok(k) => k.0,
        Err(e) => format!("(error: {e})"),
    };
    let d = DashboardData {
        active_kid,
        jwks,
        issuer_url: s.issuer_url.clone(),
        may_act_backend: s.may_act_backend.clone(),
        idempotency_backend: s.idempotency_backend.clone(),
        oauth_rate_per_min: s.oauth_rate_per_min,
        trusted_issuers: s
            .trusted_issuers
            .iter()
            .map(|(u, r, _)| (u.clone(), *r))
            .collect(),
        audience_realms: s.audience_realms.clone(),
    };
    render(Page::Dashboard, views::dashboard(&d))
}

// ───────────────────────── inspect ─────────────────────────────────

pub async fn inspect_form(headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    render(Page::Inspect, views::inspect_form_view(None))
}

#[derive(Deserialize)]
pub struct InspectForm {
    token: String,
}

pub async fn inspect_submit(headers: HeaderMap, Form(f): Form<InspectForm>) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    match decode_unverified(&f.token) {
        Ok(view) => render(Page::Inspect, views::inspect_result(&view)),
        Err(e) => render(Page::Inspect, views::inspect_error(&e)),
    }
}

/// Decode a JWT *without* verifying its signature — for the inspect
/// view. Returns the header, full claims body, and a flattened
/// delegation chain (oldest → newest).
fn decode_unverified(token: &str) -> Result<DecodedToken, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 {
        return Err("not a JWS compact serialisation (expected 3 dot-separated segments)".into());
    }
    let hdr_bytes = URL_SAFE_NO_PAD
        .decode(parts[0])
        .map_err(|e| format!("header is not base64url: {e}"))?;
    let claim_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|e| format!("claims are not base64url: {e}"))?;
    let header: serde_json::Value =
        serde_json::from_slice(&hdr_bytes).map_err(|e| format!("header is not JSON: {e}"))?;
    let claims: serde_json::Value =
        serde_json::from_slice(&claim_bytes).map_err(|e| format!("claims are not JSON: {e}"))?;

    // Flatten the act chain. The top-level subject is always the first
    // step; nested `act` objects come next in nesting order.
    let mut chain: Vec<DelegationStep> = Vec::new();
    if let Some(sub) = claims.get("sub").and_then(|v| v.as_str()) {
        chain.push(DelegationStep {
            principal_id: sub.to_string(),
            realm: realm_from_sub_hint(sub),
            issued_at_unix: claims
                .get("iat")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default(),
        });
    }
    let iat = claims
        .get("iat")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default();
    let mut act_cursor = claims.get("act").cloned();
    while let Some(act) = act_cursor {
        if let Some(sub) = act.get("sub").and_then(|v| v.as_str()) {
            chain.push(DelegationStep {
                principal_id: sub.to_string(),
                realm: realm_from_sub_hint(sub),
                issued_at_unix: iat,
            });
        }
        act_cursor = act.get("act").cloned();
    }
    // Try the typed parse too — if it succeeds it's a sanity check on
    // the chain length. (We don't currently surface that mismatch.)
    if let Some(act_v) = claims.get("act") {
        let _ = serde_json::from_value::<ActChain>(act_v.clone());
    }

    Ok(DecodedToken {
        header,
        claims,
        chain,
    })
}

/// Heuristic to render a colour for the chain step. Real realm
/// classification on the wire is derived from the issuer; we don't
/// have the trusted-issuer map here so we guess from sub prefix.
fn realm_from_sub_hint(sub: &str) -> Realm {
    if sub.starts_with("spiffe://") {
        Realm::Agent
    } else if sub.starts_with("operator:") {
        Realm::Operator
    } else if sub.starts_with("customer:") {
        Realm::Customer
    } else {
        Realm::Anonymous
    }
}

// ───────────────────────── playground ──────────────────────────────

pub async fn playground(headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    render(Page::Playground, views::playground())
}

#[derive(Deserialize)]
pub struct PlaygroundMintForm {
    agent_id: String,
    aud: String,
    #[serde(default)]
    scope: String,
    #[serde(default = "default_ttl")]
    ttl_secs: u64,
    caller_id: String,
}

const fn default_ttl() -> u64 {
    300
}

pub async fn playground_mint(
    State(s): State<WebUiState>,
    headers: HeaderMap,
    Form(f): Form<PlaygroundMintForm>,
) -> Response {
    let caller = match require_operator(&headers) {
        Ok(c) => CallerPrincipal {
            id: f.caller_id.clone(),
            realm: c.realm,
        },
        Err(r) => return r,
    };
    if !f.agent_id.starts_with("spiffe://") {
        return fragment(views::playground_result(
            "Mint failed",
            400,
            "agent id must be a spiffe:// URI",
        ));
    }
    if let Err(e) = s.attestor.attest(&caller).await {
        return fragment(views::playground_result(
            "Mint forbidden",
            403,
            &e.to_string(),
        ));
    }
    let req = AgentIssueRequest {
        spiffe_id: f.agent_id,
        aud: vec![f.aud],
        scope: if f.scope.is_empty() { None } else { Some(f.scope) },
        ttl: Duration::from_secs(f.ttl_secs.min(300)),
        may_act: None,
    };
    match s.issuer.issue(req).await {
        Ok(resp) => {
            let body = serde_json::json!({
                "jwt": resp.jwt,
                "kid": resp.kid,
                "jti": resp.jti,
                "expires_at_unix": resp.expires_at_unix,
            });
            fragment(views::playground_result(
                "Minted",
                200,
                &serde_json::to_string_pretty(&body).unwrap_or_default(),
            ))
        }
        Err(e) => {
            let (code, kind) = match e {
                IssueError::InvalidRequest(_) => (400, "invalid_request"),
                IssueError::Policy(_) => (422, "policy_violation"),
                IssueError::Core(_) => (500, "server_error"),
            };
            fragment(views::playground_result(
                &format!("Mint failed ({kind})"),
                code,
                &e.to_string(),
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct PlaygroundExchangeForm {
    subject_token: String,
    #[serde(default)]
    actor_token: String,
    audience: String,
    #[serde(default)]
    scope: String,
    idempotency_key: String,
}

pub async fn playground_exchange(
    State(s): State<WebUiState>,
    headers: HeaderMap,
    Form(f): Form<PlaygroundExchangeForm>,
) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    let req = ExchangeRequest {
        grant_type: TOKEN_EXCHANGE_GRANT.to_string(),
        subject_token: f.subject_token,
        subject_token_type: JWT_TOKEN_TYPE.to_string(),
        actor_token: if f.actor_token.is_empty() {
            None
        } else {
            Some(f.actor_token)
        },
        actor_token_type: Some(JWT_TOKEN_TYPE.to_string()),
        audience: f.audience.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        resource: None,
        scope: if f.scope.is_empty() { None } else { Some(f.scope) },
        requested_token_type: None,
    };
    let idem = f.idempotency_key;
    match s.broker.exchange(&req, Some(idem.as_str())).await {
        Ok(resp) => {
            let body = serde_json::to_value(&resp).unwrap_or(serde_json::Value::Null);
            fragment(views::playground_result(
                "Exchanged",
                200,
                &serde_json::to_string_pretty(&body).unwrap_or_default(),
            ))
        }
        Err(e) => {
            let status = e.http_status();
            fragment(views::playground_result(
                &format!("Exchange failed ({})", e.oauth_error_code()),
                status,
                &broker_error_desc(&e),
            ))
        }
    }
}

fn broker_error_desc(e: &BrokerError) -> String {
    let s = e.to_string();
    s.split_once(": ").map_or(s.clone(), |(_, rest)| rest.to_string())
}

#[derive(Deserialize)]
pub struct PlaygroundVerifyForm {
    token: String,
    expected_audience: String,
}

pub async fn playground_verify(
    State(s): State<WebUiState>,
    headers: HeaderMap,
    Form(f): Form<PlaygroundVerifyForm>,
) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    match s.broker.verify(&f.token, &f.expected_audience).await {
        Ok(resolved) => {
            let body = serde_json::json!({
                "valid": true,
                "principal": {
                    "id": resolved.id,
                    "realm": resolved.realm,
                    "delegation_chain": resolved.delegation_chain,
                    "scopes": resolved.scopes(),
                }
            });
            fragment(views::playground_result(
                "Valid",
                200,
                &serde_json::to_string_pretty(&body).unwrap_or_default(),
            ))
        }
        Err(e) => {
            let body = serde_json::json!({
                "valid": false,
                "error": e.wire_code(),
                "error_description": e.to_string(),
            });
            fragment(views::playground_result(
                &format!("Invalid ({})", e.wire_code()),
                200,
                &serde_json::to_string_pretty(&body).unwrap_or_default(),
            ))
        }
    }
}

fn fragment(body: Markup) -> Response {
    Html(body.into_string()).into_response()
}

// ─────────────────────────── keys ──────────────────────────────────

pub async fn keys_view(State(s): State<WebUiState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    let jwks = match s.key_store.jwks().await {
        Ok(j) => j,
        Err(e) => return error_page(Page::Keys, &format!("key store error: {e}")),
    };
    let active_kid = match s.key_store.active_kid().await {
        Ok(k) => k.0,
        Err(e) => format!("(error: {e})"),
    };
    let d = KeysViewData {
        active_kid,
        jwks,
        rotation_enabled: s.rotation_enabled && s.key_store_path.is_some(),
    };
    render(Page::Keys, views::keys_view(&d))
}

pub async fn keys_rotate(State(s): State<WebUiState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    if !s.rotation_enabled {
        return render(
            Page::Keys,
            views::keys_rotate_error("rotation disabled for this deployment"),
        );
    }
    let dir = match &s.key_store_path {
        Some(p) => p.clone(),
        None => {
            return render(
                Page::Keys,
                views::keys_rotate_error("key store path unknown — cannot write a new key"),
            )
        }
    };
    match rotate_key_on_disk(&dir).await {
        Ok(kid) => render(Page::Keys, views::keys_rotate_result(&kid)),
        Err(e) => render(Page::Keys, views::keys_rotate_error(&e)),
    }
}

/// Generate a new ES256 keypair, write it as `<chrono>.active.pem`,
/// and demote the previous `*.active.pem` to a plain `*.pem`.
///
/// Returns the new key's intended kid (the file stem); the actual kid
/// will be the RFC-7638 thumbprint computed by the next reload of the
/// key store.
async fn rotate_key_on_disk(dir: &std::path::Path) -> Result<String, String> {
    use p256::pkcs8::{EncodePrivateKey, LineEnding};
    use p256::SecretKey;

    // Demote any existing *.active.pem to *.pem (preserving rotation
    // window — the verifier still trusts it until the next reload).
    let mut rd = tokio::fs::read_dir(dir).await.map_err(|e| e.to_string())?;
    while let Some(ent) = rd.next_entry().await.map_err(|e| e.to_string())? {
        let p = ent.path();
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            if name.ends_with(".active.pem") {
                let stem = name.trim_end_matches(".active.pem");
                let demoted = dir.join(format!("{stem}.pem"));
                tokio::fs::rename(&p, &demoted)
                    .await
                    .map_err(|e| format!("demoting {name}: {e}"))?;
            }
        }
    }

    // Generate new keypair.
    let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
    let pem = sk
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|e| format!("encoding pkcs8: {e}"))?
        .to_string();
    let stem = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let path = dir.join(format!("{stem}.active.pem"));
    tokio::fs::write(&path, pem)
        .await
        .map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(stem)
}

// ─────────────────────────── config ────────────────────────────────

pub async fn config_view(State(s): State<WebUiState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_operator(&headers) {
        return r;
    }
    let trusted_issuers: Vec<TrustedIssuerRow> = s
        .trusted_issuers
        .iter()
        .map(|(url, realm, path)| TrustedIssuerRow {
            url: url.clone(),
            realm: *realm,
            pubkey_path: path.clone(),
        })
        .collect();
    let trusted_issuers_env_string = s
        .trusted_issuers
        .iter()
        .map(|(u, r, p)| format!("{u}={r:?}={p}"))
        .collect::<Vec<_>>()
        .join(";");
    let audience_realms: Vec<AudienceRealmRow> = s
        .audience_realms
        .iter()
        .map(|(a, r)| AudienceRealmRow {
            audience: a.clone(),
            realm: *r,
        })
        .collect();
    let audience_realms_env_string = s
        .audience_realms
        .iter()
        .map(|(a, r)| format!("{a}={r:?}"))
        .collect::<Vec<_>>()
        .join(";");
    render(
        Page::Config,
        views::config_view(&ConfigViewData {
            trusted_issuers,
            trusted_issuers_env_string,
            audience_realms,
            audience_realms_env_string,
        }),
    )
}

// ─────────────────────── static assets ─────────────────────────────

pub async fn static_asset(AxPath(path): AxPath<String>) -> Response {
    match Assets::get(&path) {
        Some(file) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.essence_str().to_string()),
                    (header::CACHE_CONTROL, "public, max-age=3600".to_string()),
                ],
                file.data,
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

// ─────────────────── allow `GET /admin/` redirect ──────────────────

#[allow(dead_code)]
pub async fn redirect_to_dashboard() -> Redirect {
    Redirect::permanent("/admin")
}

// ───────────────────────── helpers ─────────────────────────────────

fn error_page(active: Page, msg: &str) -> Response {
    let body = maud::html! { div.notice.err { (msg) } };
    render(active, body)
}

// ─────────────────────────── tests ─────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use aim_broker::{AllowAllMayActChecker, BrokerConfig, InMemoryVerifier, IssuerConfig};
    use aim_core::{FileKeyStore, InMemoryIdempotency, JwtSigner};
    use aim_issuer::{DefaultIssuer, StubAttestor};
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use p256::pkcs8::{EncodePrivateKey, LineEnding};
    use tower::ServiceExt as _;

    const AIM_ISS: &str = "https://aim.test";

    async fn build_state() -> (WebUiState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let sk = p256::SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        std::fs::write(
            dir.path().join("k1.active.pem"),
            sk.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes(),
        )
        .unwrap();
        let key_store: Arc<dyn KeyStore> =
            Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(key_store.clone()));
        let issuer: Arc<dyn AgentIssuer> =
            Arc::new(DefaultIssuer::new(signer.clone(), AIM_ISS));
        let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);
        let jwks = key_store.jwks().await.unwrap();
        let first = jwks.keys.first().unwrap();
        let verifier = Arc::new(InMemoryVerifier::new(vec![IssuerConfig::from_jwk(
            AIM_ISS,
            Realm::Agent,
            first,
        )
        .unwrap()]));
        let broker = Arc::new(aim_broker::Broker::new(
            signer,
            verifier,
            Arc::new(InMemoryIdempotency::new()),
            Arc::new(AllowAllMayActChecker),
            BrokerConfig::new(AIM_ISS),
        ));
        let state = WebUiState {
            issuer,
            attestor,
            key_store,
            broker,
            issuer_url: AIM_ISS.to_string(),
            may_act_backend: "AllowAll (dev)".to_string(),
            idempotency_backend: "in-memory".to_string(),
            oauth_rate_per_min: 60,
            trusted_issuers: vec![],
            audience_realms: vec![],
            key_store_path: Some(dir.path().to_path_buf()),
            rotation_enabled: true,
        };
        (state, dir)
    }

    fn router(state: WebUiState) -> axum::Router {
        crate::build_webui_router().with_state(state)
    }

    async fn body_string(resp: Response) -> String {
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&b).into_owned()
    }

    #[tokio::test]
    async fn dashboard_renders_for_operator() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let resp = app
            .oneshot(
                Request::get("/admin")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = body_string(resp).await;
        assert!(body.contains("AIM Console"));
        assert!(body.contains("Key store"));
        assert!(body.contains("Active kid"));
        assert!(body.contains("Broker policy"));
    }

    #[tokio::test]
    async fn dashboard_rejects_non_operator() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let resp = app
            .oneshot(
                Request::get("/admin")
                    .header("x-caller-realm", "Customer")
                    .header("x-caller-id", "customer:hi")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn dashboard_rejects_missing_headers() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let resp = app
            .oneshot(Request::get("/admin").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn static_asset_served() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let resp = app
            .oneshot(
                Request::get("/admin/_static/style.css")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.starts_with("text/css"), "got {ct}");
        let body = body_string(resp).await;
        assert!(body.contains(":root"));
    }

    #[tokio::test]
    async fn inspect_decodes_payload() {
        let (st, _dir) = build_state().await;
        // Build a JWS-like token; signature segment is irrelevant for the decoder.
        let header = URL_SAFE_NO_PAD.encode(b"{\"alg\":\"ES256\",\"typ\":\"JWT\"}");
        let claims = URL_SAFE_NO_PAD.encode(
            r#"{"iss":"https://aim.test","sub":"spiffe://x/agent/1","aud":["https://gw"],"iat":1700,"exp":2000,"jti":"abc"}"#,
        );
        let token = format!("{header}.{claims}.SIG");

        let app = router(st);
        let body = format!("token={}", urlencoding(&token));
        let resp = app
            .oneshot(
                Request::post("/admin/inspect")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("Delegation chain"));
        assert!(html.contains("spiffe://x/agent/1"));
    }

    #[tokio::test]
    async fn inspect_rejects_malformed() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let body = format!("token={}", urlencoding("not-a-jwt"));
        let resp = app
            .oneshot(
                Request::post("/admin/inspect")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("not a JWS compact serialisation"));
    }

    #[tokio::test]
    async fn playground_mint_succeeds_for_valid_spiffe_id() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let body = serde_urlencoded::to_string([
            ("agent_id", "spiffe://x/agent/1"),
            ("aud", "https://gw.example"),
            ("scope", "read"),
            ("ttl_secs", "60"),
            ("caller_id", "operator:test"),
        ])
        .unwrap();
        let resp = app
            .oneshot(
                Request::post("/admin/playground/mint")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("Minted"), "{html}");
        assert!(html.contains("HTTP 200"));
    }

    #[tokio::test]
    async fn playground_mint_rejects_non_spiffe() {
        let (st, _dir) = build_state().await;
        let app = router(st);
        let body = serde_urlencoded::to_string([
            ("agent_id", "not-a-spiffe"),
            ("aud", "https://gw"),
            ("ttl_secs", "60"),
            ("caller_id", "operator:test"),
        ])
        .unwrap();
        let resp = app
            .oneshot(
                Request::post("/admin/playground/mint")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let html = body_string(resp).await;
        assert!(html.contains("Mint failed"));
        assert!(html.contains("spiffe://"));
    }

    #[tokio::test]
    async fn keys_view_renders_and_rotation_writes_new_active_file() {
        let (st, dir) = build_state().await;
        let app = router(st);

        // GET /admin/keys renders.
        let resp = app
            .clone()
            .oneshot(
                Request::get("/admin/keys")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("Active key"));

        // POST /admin/keys/rotate creates a new *.active.pem and
        // demotes the previous one.
        let resp = app
            .oneshot(
                Request::post("/admin/keys/rotate")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("New active key"), "{html}");

        // The old active file is now demoted; exactly one new *.active.pem exists.
        let mut actives = 0;
        let mut demoted = 0;
        for ent in std::fs::read_dir(dir.path()).unwrap().flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.ends_with(".active.pem") {
                actives += 1;
            } else if std::path::Path::new(&name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pem"))
            {
                demoted += 1;
            }
        }
        assert_eq!(actives, 1, "expected exactly one .active.pem after rotation");
        assert_eq!(demoted, 1, "expected the previous .active.pem to be demoted");
    }

    #[tokio::test]
    async fn config_renders_canonical_env_strings() {
        let (mut st, _dir) = build_state().await;
        st.trusted_issuers = vec![(
            "https://logto.example".to_string(),
            Realm::Customer,
            "/etc/aim/logto.pem".to_string(),
        )];
        st.audience_realms = vec![("https://admin.example".to_string(), Realm::Operator)];
        let app = router(st);
        let resp = app
            .oneshot(
                Request::get("/admin/config")
                    .header("x-caller-realm", "Operator")
                    .header("x-caller-id", "operator:test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = body_string(resp).await;
        assert!(html.contains("https://logto.example=Customer=/etc/aim/logto.pem"));
        assert!(html.contains("https://admin.example=Operator"));
    }

    fn urlencoding(s: &str) -> String {
        serde_urlencoded::to_string([("k", s)])
            .unwrap()
            .trim_start_matches("k=")
            .to_string()
    }
}

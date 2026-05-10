//! `aim-server` library surface — the axum `Router` and its handlers.
//!
//! The binary (`main.rs`) wires config + a `TcpListener` around
//! [`build_router`]. Tests exercise the router directly via
//! `tower::ServiceExt::oneshot`.
//!
//! ## Routes (Phase 2 scope)
//!
//! | Method | Path | Auth | Notes |
//! |---|---|---|---|
//! | GET  | `/healthz` | none | liveness |
//! | GET  | `/.well-known/jwks.json` | none | public keyset (RFC 7517) |
//! | POST | `/agents/{id}/tokens` | caller headers | mint agent token; mesh-only |
//!
//! ## Phase 2 caller authentication
//!
//! The issuance route reads `X-Caller-Realm` + `X-Caller-Id` headers
//! and runs them through the [`aim_issuer::Attestor`]. **Phase 5
//! replaces this with bearer-JWT verification via
//! `agent-identity-resolver`.** Until then the route's safety rests on
//! the deployment topology: it is mesh-only, so only operator
//! workstations can reach it. The `X-Caller-*` headers carry no
//! authority on a public network — which is why this route must never
//! be publicly exposed.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use aim_core::KeyStore;
use aim_issuer::{
    AgentIssueRequest, AgentIssuer, AttestError, Attestor, CallerPrincipal, IssueError,
    MayActPrincipal,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// Shared server state.
#[derive(Clone)]
pub struct AppState {
    pub issuer: Arc<dyn AgentIssuer>,
    pub attestor: Arc<dyn Attestor>,
    pub key_store: Arc<dyn KeyStore>,
}

/// Build the axum router for the given state.
#[must_use]
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/.well-known/jwks.json", get(jwks))
        .route("/agents/{id}/tokens", post(issue_agent_token))
        .with_state(state)
}

async fn healthz() -> &'static str {
    "ok\n"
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
    use aim_core::{Claims, FileKeyStore, JwtSigner};
    use aim_issuer::{DefaultIssuer, StubAttestor};
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;
    use tower::ServiceExt as _;

    fn test_state() -> (AppState, String) {
        let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        std::fs::write(dir.path().join("k.active.pem"), priv_pem).unwrap();
        let key_store: Arc<dyn KeyStore> = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(key_store.clone()));
        let issuer: Arc<dyn AgentIssuer> =
            Arc::new(DefaultIssuer::new(signer, "https://aim.example"));
        let attestor: Arc<dyn Attestor> = Arc::new(StubAttestor);
        (
            AppState {
                issuer,
                attestor,
                key_store,
            },
            pub_pem,
        )
    }

    async fn body_json(resp: Response) -> serde_json::Value {
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn healthz_ok() {
        let (state, _) = test_state();
        let app = build_router(state);
        let resp = app
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn jwks_serves_keyset() {
        let (state, _) = test_state();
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
        let (state, pub_pem) = test_state();
        let app = build_router(state);
        let body = serde_json::json!({
            "aud": ["https://gateway.example"],
            "scope": "hosting.read",
            "ttl_secs": 120
        });
        let resp = app
            .oneshot(
                Request::post("/agents/spiffe:%2F%2Ftas.twn.network%2Fagent%2F01HXX/tokens")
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
        assert_eq!(decoded.claims.sub, "spiffe://tas.twn.network/agent/01HXX");
        assert_eq!(decoded.claims.scope.as_deref(), Some("hosting.read"));
    }

    #[tokio::test]
    async fn issue_forbidden_for_customer() {
        let (state, _) = test_state();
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
        let (state, _) = test_state();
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
        let (state, _) = test_state();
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
        let (state, _) = test_state();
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
        let (state, _) = test_state();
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
        let (state, _) = test_state();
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
}

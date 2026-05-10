//! `GET /healthz` and `GET /.well-known/aim-configuration`.

use axum::{extract::State, Json};
use serde_json::{json, Value};

use crate::router::AppState;

/// `200` with `{"status":"ok","issuer":"<name>","verifier":"<name>"}`.
/// (Spec §"HTTP routes" — `/healthz`.)
pub async fn healthz(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "issuer": state.issuer.name(),
        "verifier": state.verifier.name(),
    }))
}

/// Discovery JSON. `grant_types_supported` MUST contain
/// `urn:ietf:params:oauth:grant-type:token-exchange` even while
/// iter-16's `/issue` returns `501` (forward-compat with iter-17).
pub async fn discovery(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "issuer": state.issuer_url,
        "grant_types_supported": [
            "urn:ietf:params:oauth:grant-type:token-exchange"
        ],
        "token_endpoint": format!("{}/issue", state.issuer_url),
        "verify_endpoint": format!("{}/verify", state.issuer_url),
        "jwks_uri": state.jwks_url,
        "subject_token_types_supported": [
            "urn:ietf:params:oauth:token-type:jwt"
        ],
        "actor_token_types_supported": [
            "urn:ietf:params:oauth:token-type:jwt"
        ],
    }))
}

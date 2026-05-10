//! `POST /verify` — delegates to the configured `TokenVerifier`.

use aim_core::{AimError, VerifyRequest};
use axum::{
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use crate::router::AppState;

/// Spec MUST 8: parse the JSON body, dispatch to the verifier, map
/// the four outcome shapes (200 / 400 / 401 / 500).
pub async fn handle(State(state): State<AppState>, body: Bytes) -> Response {
    let req: VerifyRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": "invalid_request",
                    "error_description": format!("{e}"),
                })),
            )
                .into_response();
        }
    };

    match state.verifier.verify(&req).await {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(AimError::Verify(inner)) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "invalid_token",
                "error_description": format!("{inner}"),
            })),
        )
            .into_response(),
        Err(other) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "error": "internal",
                "error_description": format!("{other}"),
            })),
        )
            .into_response(),
    }
}

//! `POST /issue` — iter-16 always returns `501`.
//!
//! Spec MUST 9: even malformed input returns `501` (we don't pretend
//! to validate a body we can't honour). iter-17 lands the real grant
//! at this same path.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub async fn handle() -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "error": "not_implemented",
            "spec": "docs/specs/iter-17-twn-aim-token-exchange.md",
        })),
    )
        .into_response()
}

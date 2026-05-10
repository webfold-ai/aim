//! Axum router + shared application state.

use std::sync::Arc;

use aim_core::{TokenIssuer, TokenStore, TokenVerifier};
use axum::{
    routing::{get, post},
    Router,
};
use tower_http::{cors::CorsLayer, trace::TraceLayer};

use crate::handlers;

/// Shared state passed to every handler. Spec §"Public surface —
/// aim-server" lists `issuer` + `verifier` + `store` as required
/// fields; we add `issuer_url` + `jwks_url` for the discovery handler.
#[derive(Clone)]
pub struct AppState {
    pub issuer: Arc<dyn TokenIssuer>,
    pub verifier: Arc<dyn TokenVerifier>,
    pub store: Arc<dyn TokenStore>,
    /// `AIM_ISSUER_URL` (used in `/.well-known/aim-configuration`).
    pub issuer_url: String,
    /// `AIM_JWKS_URL` (echoed in discovery as `jwks_uri`).
    pub jwks_url: String,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("issuer", &self.issuer.name())
            .field("verifier", &self.verifier.name())
            .field("issuer_url", &self.issuer_url)
            .field("jwks_url", &self.jwks_url)
            .finish_non_exhaustive()
    }
}

/// Build the axum router. Spec MUST 7: `TraceLayer` and a permissive
/// `CorsLayer` MUST be applied to every route.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(handlers::health::healthz))
        .route(
            "/.well-known/aim-configuration",
            get(handlers::health::discovery),
        )
        .route("/verify", post(handlers::verify::handle))
        .route("/issue", post(handlers::issue::handle))
        .with_state(state)
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
}

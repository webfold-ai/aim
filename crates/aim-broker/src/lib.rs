//! `aim-broker` — RFC 8693 token-exchange grant.
//!
//! Implements iter-17 (`sanguinehost/ferrousgate/docs/specs/iter-17-twn-aim-token-exchange.md`).
//! See `docs/ARCHITECTURE.md` § `aim-broker` for the request flow and
//! `docs/ROADMAP.md` § Phase 3 for the implementation sequence.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod verify;
pub use verify::{InMemoryVerifier, IssuerConfig, ResolvedToken, TokenVerifier};

use aim_core::CoreError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BrokerError {
    /// `audience` parameter absent (iter-17 §2 / iter-17a §rec-1).
    #[error("invalid_target: audience required")]
    AudienceRequired,
    /// `Idempotency-Key` header absent (iter-17 §3 / iter-17a §rec-4).
    #[error("invalid_request: idempotency-key required")]
    IdempotencyKeyRequired,
    /// Cross-realm exchange (iter-17 §6 / iter-17a §rec-5).
    #[error("invalid_target: cross-realm exchange denied")]
    CrossRealm,
    /// Depth cap exceeded (iter-17 §7 / iter-17a §rec-6).
    #[error("invalid_request: delegation_depth={got} exceeds max={max}")]
    DepthExceeded { got: usize, max: usize },
    /// `actor_token` absent for agent-realm audience (iter-17 §9).
    #[error("invalid_request: actor_token required for agent realm")]
    ActorTokenRequired,
    /// SpiceDB `may_act_as` denied (iter-17 §12).
    #[error("invalid_grant: may_act denied")]
    MayActDenied,
    /// SpiceDB unreachable (iter-17 §12).
    #[error("temporarily_unavailable: {0}")]
    SpiceDbUnavailable(String),
    /// Subject token failed verification.
    #[error("invalid_grant: subject_token: {0}")]
    SubjectToken(String),
    /// Actor token failed verification.
    #[error("invalid_grant: actor_token: {0}")]
    ActorToken(String),
    /// `requested_token_type` other than `urn:...:jwt` (iter-17 §11).
    #[error("invalid_request: requested_token_type unsupported")]
    UnsupportedRequestedTokenType,
    /// Replay of `actor_token.jti` (iter-17 §10).
    #[error("invalid_grant: actor_token replayed")]
    ActorReplay,
    /// Flat-list `delegation_chain` in subject token (iter-17 §4).
    #[error("invalid_request: flat-list act chain")]
    FlatActChain,
    #[error("core: {0}")]
    Core(#[from] CoreError),
}

#[derive(Clone, Debug, Deserialize)]
pub struct ExchangeRequest {
    pub grant_type: String,
    pub subject_token: String,
    pub subject_token_type: String,
    pub actor_token: Option<String>,
    pub actor_token_type: Option<String>,
    pub audience: Vec<String>,
    pub resource: Option<String>,
    pub scope: Option<String>,
    pub requested_token_type: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExchangeResponse {
    pub access_token: String,
    pub issued_token_type: String,
    pub token_type: String,
    pub expires_in: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Phase 3 entrypoint — wires together subject-token verification,
/// realm policy, depth check, may_act, scope attenuation, signing,
/// idempotency cache, audit log.
pub async fn exchange(
    _req: &ExchangeRequest,
    _idempotency_key: &str,
) -> Result<ExchangeResponse, BrokerError> {
    // Phase 3 not yet implemented; see docs/ROADMAP.md.
    Err(BrokerError::SubjectToken(
        "exchange() — Phase 3 not yet implemented".into(),
    ))
}

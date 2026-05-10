//! `aim-issuer` — initial agent-token issuance.
//!
//! Mints agent identity (no upstream subject) for two call sites:
//! - Agent self-registration via attestation (deferred — iter-19)
//! - Operator-attested bootstrap for development
//!
//! See `docs/ARCHITECTURE.md` § `aim-issuer` and `docs/ROADMAP.md`
//! § Phase 2.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use aim_core::{Claims, CoreError, JwtSigner};
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IssueError {
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
    #[error("issuer policy: {0}")]
    Policy(String),
    #[error("core: {0}")]
    Core(#[from] CoreError),
}

#[derive(Clone, Debug)]
pub struct AgentIssueRequest {
    pub spiffe_id: String,
    pub aud: Vec<String>,
    pub scope: Option<String>,
    pub ttl: Duration,
    pub may_act: Option<MayActPrincipal>,
}

#[derive(Clone, Debug)]
pub struct MayActPrincipal {
    pub sub: String,
    pub iss: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AgentIssueResponse {
    pub jwt: String,
    pub kid: String,
    pub jti: String,
    pub expires_at_unix: u64,
}

#[async_trait]
pub trait AgentIssuer: Send + Sync {
    async fn issue(&self, req: AgentIssueRequest) -> Result<AgentIssueResponse, IssueError>;
}

/// Default `AgentIssuer` impl — wraps `JwtSigner`, applies issuer
/// policy (max TTL, audience allow-list, scope vocabulary).
pub struct DefaultIssuer {
    #[allow(dead_code)] // used in Phase 2 implementation
    signer: Arc<JwtSigner>,
    #[allow(dead_code)]
    issuer_url: String,
    #[allow(dead_code)]
    max_ttl: Duration,
}

impl DefaultIssuer {
    #[must_use]
    pub fn new(signer: Arc<JwtSigner>, issuer_url: String, max_ttl: Duration) -> Self {
        Self {
            signer,
            issuer_url,
            max_ttl,
        }
    }
}

#[async_trait]
impl AgentIssuer for DefaultIssuer {
    async fn issue(&self, req: AgentIssueRequest) -> Result<AgentIssueResponse, IssueError> {
        // Phase 2 implementation:
        //   1. Validate req.spiffe_id starts with "spiffe://"
        //   2. Validate req.aud is non-empty
        //   3. Cap req.ttl at self.max_ttl
        //   4. Build Claims { iss=self.issuer_url, sub=spiffe_id, aud, exp, iat, jti, scope, may_act }
        //   5. Self.signer.sign(&claims)
        //   6. Audit-log the issuance
        let _ = (&req, std::any::type_name::<Claims>());
        Err(IssueError::Policy(
            "DefaultIssuer::issue — Phase 2 not yet implemented".into(),
        ))
    }
}

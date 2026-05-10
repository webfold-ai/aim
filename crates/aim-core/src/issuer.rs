//! Token-issuance trait + iter-16's `StubIssuer`.
//!
//! `StubIssuer::issue` always returns
//! [`AimError::NotImplemented`] pointing at the iter-17 spec. iter-17
//! lands `RfcExchangeIssuer` which replaces this stub.

use async_trait::async_trait;

use crate::{AimError, IssueRequest, IssueResponse};

/// Path to the iter-17 spec — referenced verbatim in the
/// `NotImplemented` variant. Spec MUST 4 forbids per-call formatting.
pub(crate) const ITER17_SPEC_PATH: &str = "docs/specs/iter-17-twn-aim-token-exchange.md";

/// Trait for token-issuance backends. iter-16 ships [`StubIssuer`];
/// iter-17 lands the real RFC 8693 grant.
#[async_trait]
pub trait TokenIssuer: Send + Sync {
    /// Attempt to issue a token. Returns [`AimError::NotImplemented`]
    /// in iter-16's `StubIssuer`.
    async fn issue(&self, req: &IssueRequest) -> Result<IssueResponse, AimError>;

    /// Stable name of the issuer — used in audit log + `/healthz`.
    fn name(&self) -> &'static str;
}

/// Iter-16's no-op issuer. Always returns
/// [`AimError::NotImplemented`].
#[derive(Debug, Default, Clone, Copy)]
pub struct StubIssuer;

impl StubIssuer {
    /// Construct a new stub issuer. (Trivial — kept for symmetry with
    /// future issuers that take constructor arguments.)
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait]
impl TokenIssuer for StubIssuer {
    async fn issue(&self, _req: &IssueRequest) -> Result<IssueResponse, AimError> {
        Err(AimError::NotImplemented {
            spec: ITER17_SPEC_PATH,
        })
    }

    fn name(&self) -> &'static str {
        "stub"
    }
}

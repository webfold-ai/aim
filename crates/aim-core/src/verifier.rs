//! Token-verification trait + iter-16b's `StubVerifier`.
//!
//! In iter-16 (ferrousgate's `twn-aim-core`) this module shipped
//! `ResolverVerifier`, which wrapped `gateway-identity-resolver`'s
//! `RealmRouter`. iter-16b drops that dep — AIM is now standalone —
//! so the production verifier path is split:
//!
//! - This crate ships [`StubVerifier`], a deterministic in-process
//!   verifier suitable for tests + the `aim-server` binary's
//!   no-real-IdP fallback.
//! - **iter-16c** (deferred) re-implements the three concrete
//!   resolvers (Zeroid / Logto / Kanidm) inside AIM, mirroring
//!   ferrousgate's iter-13 surface.

use async_trait::async_trait;

use crate::{AimError, Principal, VerifyRequest, VerifyResponse};

/// Trait for token-verification backends.
#[async_trait]
pub trait TokenVerifier: Send + Sync {
    /// Verify a JWT and return the resolved [`Principal`].
    ///
    /// # Errors
    /// Returns the appropriate [`AimError`] variant for verification
    /// failure, store unavailability, or invalid request shape.
    async fn verify(&self, req: &VerifyRequest) -> Result<VerifyResponse, AimError>;

    /// Stable name of the verifier — used in audit log + `/healthz`.
    fn name(&self) -> &'static str;
}

/// Iter-16b's verifier — deterministic stub. Returns the configured
/// principal on every call (or, if constructed via [`StubVerifier::denying`],
/// a fixed `AimError::InvalidRequest`). Suitable for binary defaults
/// and route-shape integration tests.
///
/// iter-16c lands real verifiers for Zeroid / Logto / Kanidm.
pub struct StubVerifier {
    mode: StubMode,
}

enum StubMode {
    Allow(Principal),
    Deny(String),
}

impl std::fmt::Debug for StubVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match &self.mode {
            StubMode::Allow(_) => "allow",
            StubMode::Deny(_) => "deny",
        };
        f.debug_struct("StubVerifier")
            .field("mode", &kind)
            .finish_non_exhaustive()
    }
}

impl StubVerifier {
    /// Construct a verifier that returns the given [`Principal`] on
    /// every `verify` call.
    #[must_use]
    pub fn allowing(principal: Principal) -> Self {
        Self {
            mode: StubMode::Allow(principal),
        }
    }

    /// Construct a verifier that always errors with
    /// [`AimError::InvalidRequest`] carrying the supplied message.
    #[must_use]
    pub fn denying(reason: impl Into<String>) -> Self {
        Self {
            mode: StubMode::Deny(reason.into()),
        }
    }
}

#[async_trait]
impl TokenVerifier for StubVerifier {
    async fn verify(&self, _req: &VerifyRequest) -> Result<VerifyResponse, AimError> {
        match &self.mode {
            StubMode::Allow(principal) => {
                tracing::debug!(principal_id = %principal.id, "aim stub-verifier allow");
                Ok(VerifyResponse {
                    principal: principal.clone(),
                })
            }
            StubMode::Deny(reason) => {
                tracing::debug!(reason = %reason, "aim stub-verifier deny");
                Err(AimError::Verify(reason.clone()))
            }
        }
    }

    fn name(&self) -> &'static str {
        "stub"
    }
}

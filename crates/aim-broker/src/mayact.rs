//! `may_act` enforcement (iter-17 §12).
//!
//! Before minting a composite token, the broker MUST verify the actor
//! is permitted to act on behalf of the subject for the requested
//! resource. iter-17 §12 wires this to `SpiceDB`'s `may_act_as`
//! permission over the iter-13b agent schema.
//!
//! Phase 3 ships [`AllowAllMayActChecker`] (stub — always allows) so
//! the rest of the exchange flow can be exercised. Phase 4 adds the
//! SpiceDB-backed checker behind the crate's `spicedb` feature; that
//! work is gated on `sanguinehost/authzed-rs` being populated, which
//! is gated on ferrousgate iter-13b merging.
//!
//! Error mapping per iter-17 §12:
//! - `SpiceDB` returns FALSE → [`MayActError::Denied`] → `invalid_grant`
//! - `SpiceDB` unreachable    → [`MayActError::Unavailable`] → `temporarily_unavailable`
//!   (NOT `invalid_grant` — operators must distinguish "you can't"
//!   from "we can't right now").

use crate::verify::ResolvedToken;
use async_trait::async_trait;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MayActError {
    #[error("may_act denied for actor")]
    Denied,
    #[error("may_act check unavailable: {0}")]
    Unavailable(String),
}

#[async_trait]
pub trait MayActChecker: Send + Sync {
    /// Verify `actor_sub` is permitted to act on behalf of `subject`
    /// for the given `audience` (and optional fine-grained `resource`).
    ///
    /// # Errors
    /// `MayActError::Denied` if the policy forbids it;
    /// `MayActError::Unavailable` if the policy backend is unreachable.
    async fn check(
        &self,
        subject: &ResolvedToken,
        actor_sub: &str,
        audience: &[String],
        resource: Option<&str>,
    ) -> Result<(), MayActError>;
}

/// Phase 3 stub: always allows. **Not for production.** Phase 4
/// replaces this with `SpiceDbMayActChecker` (feature `spicedb`).
#[derive(Clone, Debug, Default)]
pub struct AllowAllMayActChecker;

#[async_trait]
impl MayActChecker for AllowAllMayActChecker {
    async fn check(
        &self,
        _subject: &ResolvedToken,
        _actor_sub: &str,
        _audience: &[String],
        _resource: Option<&str>,
    ) -> Result<(), MayActError> {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::Mutex;

    /// A configurable checker for tests: programmable to allow, deny,
    /// or report unavailable.
    pub(crate) struct MockMayActChecker {
        outcome: Mutex<Outcome>,
    }

    #[derive(Clone)]
    pub(crate) enum Outcome {
        Allow,
        Deny,
        Unavailable(String),
    }

    impl MockMayActChecker {
        pub(crate) fn new(outcome: Outcome) -> Self {
            Self {
                outcome: Mutex::new(outcome),
            }
        }
    }

    #[async_trait]
    impl MayActChecker for MockMayActChecker {
        async fn check(
            &self,
            _subject: &ResolvedToken,
            _actor_sub: &str,
            _audience: &[String],
            _resource: Option<&str>,
        ) -> Result<(), MayActError> {
            match self.outcome.lock().unwrap().clone() {
                Outcome::Allow => Ok(()),
                Outcome::Deny => Err(MayActError::Denied),
                Outcome::Unavailable(m) => Err(MayActError::Unavailable(m)),
            }
        }
    }
}

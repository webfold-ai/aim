//! Pluggable token store + iter-16's [`MemoryStore`].
//!
//! Persistent backends (`Postgres` / `SQLite`) are deferred to iter-22.
//! [`MemoryStore`] is sufficient for the iter-16 binary; production
//! deployments should swap it out before iter-17 ships real issuance.

use std::collections::{HashMap, HashSet};

use parking_lot::RwLock;

use crate::{AimError, IssueRequest};

/// Storage trait for issued-token records (audit + revocation lookup).
pub trait TokenStore: Send + Sync {
    /// Record an issuance. Idempotent on `jti` — overwrites silently.
    ///
    /// # Errors
    /// Returns [`AimError::Store`] if the backend is unavailable.
    fn record_issuance(&self, jti: &str, req: &IssueRequest) -> Result<(), AimError>;

    /// Look up a previously-recorded issuance.
    ///
    /// # Errors
    /// Returns [`AimError::Store`] if the backend is unavailable.
    fn lookup(&self, jti: &str) -> Result<Option<IssueRequest>, AimError>;

    /// Mark a `jti` as revoked. Does NOT delete the underlying record;
    /// `lookup` continues to return the original request.
    ///
    /// # Errors
    /// Returns [`AimError::Store`] if the backend is unavailable.
    fn revoke(&self, jti: &str) -> Result<(), AimError>;

    /// Whether the given `jti` has been revoked.
    ///
    /// # Errors
    /// Returns [`AimError::Store`] if the backend is unavailable.
    fn is_revoked(&self, jti: &str) -> Result<bool, AimError>;
}

/// In-memory implementation of [`TokenStore`]. Spec MUST 5: uses
/// `parking_lot::RwLock` over a `HashMap`, no `unsafe`.
#[derive(Debug, Default)]
pub struct MemoryStore {
    records: RwLock<HashMap<String, IssueRequest>>,
    revoked: RwLock<HashSet<String>>,
}

impl MemoryStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenStore for MemoryStore {
    fn record_issuance(&self, jti: &str, req: &IssueRequest) -> Result<(), AimError> {
        self.records.write().insert(jti.to_string(), req.clone());
        Ok(())
    }

    fn lookup(&self, jti: &str) -> Result<Option<IssueRequest>, AimError> {
        Ok(self.records.read().get(jti).cloned())
    }

    fn revoke(&self, jti: &str) -> Result<(), AimError> {
        self.revoked.write().insert(jti.to_string());
        Ok(())
    }

    fn is_revoked(&self, jti: &str) -> Result<bool, AimError> {
        Ok(self.revoked.read().contains(jti))
    }
}

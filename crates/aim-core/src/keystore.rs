//! Key custody traits.
//!
//! Phase 1 ships `FileKeyStore`; later phases add `EnvKeyStore`,
//! `KmsKeyStore`. All implementations must zero key material on drop
//! (`zeroize` crate).

use crate::errors::CoreError;
use async_trait::async_trait;

/// JWKS key id. Derived from SHA-256(public-key DER), truncated.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Kid(pub String);

#[async_trait]
pub trait KeyStore: Send + Sync {
    /// The currently-active signing key's `kid`.
    async fn active_kid(&self) -> Result<Kid, CoreError>;

    /// All `kid`s currently exposed in the JWKS, including the active
    /// one and any rotation-window predecessors.
    async fn jwks_kids(&self) -> Result<Vec<Kid>, CoreError>;

    /// Sign the given payload with the active key.
    /// Implementations MUST zero intermediate buffers.
    async fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, CoreError>;
}

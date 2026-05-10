//! ES256 JWT signer.
//!
//! Phase 1 implements `JwtSigner::sign(&Claims) -> Result<String, _>`
//! delegating to a `KeyStore`. The output JWT carries `alg=ES256`,
//! `typ=JWT`, and `kid` from the keystore's active key.

use crate::{claims::Claims, errors::CoreError, keystore::KeyStore};
use std::sync::Arc;

pub struct JwtSigner {
    #[allow(dead_code)] // used in Phase 1 implementation
    key_store: Arc<dyn KeyStore>,
}

impl JwtSigner {
    #[must_use]
    pub fn new(key_store: Arc<dyn KeyStore>) -> Self {
        Self { key_store }
    }

    /// Sign the given claims.
    ///
    /// # Errors
    /// `CoreError::Sign` on cryptographic failure;
    /// `CoreError::InvalidKey` if the key store cannot produce an
    /// active key.
    pub async fn sign(&self, _claims: &Claims) -> Result<String, CoreError> {
        // Phase 1: real implementation.
        // Stub: surface a clear "not implemented" rather than panicking.
        Err(CoreError::Sign(
            "JwtSigner::sign — Phase 1 not yet implemented".into(),
        ))
    }
}

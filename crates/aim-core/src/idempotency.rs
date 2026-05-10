//! Idempotency-Key cache.
//!
//! Per iter-17 §3 + iter-17a §rec-4: every `POST /oauth/token` request
//! MUST carry an `Idempotency-Key` header; the broker MUST cache the
//! response (success or error) for ≥ 24 h and return the cached
//! response on replay.
//!
//! `aim-core` ships an `InMemoryIdempotency` for tests and dev. The
//! production `PostgresIdempotency` lives in `aim-broker` behind a
//! feature gate to keep `aim-core` I/O-free by default.

use crate::errors::CoreError;
use async_trait::async_trait;
use std::time::Duration;

/// Cached response payload for an idempotency-key hit. Opaque blob —
/// the broker is responsible for serialising its full response shape.
#[derive(Clone, Debug)]
pub struct CachedResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[async_trait]
pub trait IdempotencyStore: Send + Sync {
    async fn get(&self, key: &str) -> Result<Option<CachedResponse>, CoreError>;
    async fn put(
        &self,
        key: &str,
        response: CachedResponse,
        ttl: Duration,
    ) -> Result<(), CoreError>;
}

/// Reference in-memory implementation. Suitable for tests and
/// single-instance dev. Production deployments need a shared
/// implementation (Postgres) so retries hit the same cache regardless
/// of which AIM replica handles them.
pub struct InMemoryIdempotency {
    // Phase 1: implement with `tokio::sync::RwLock<HashMap<String, (CachedResponse, Instant)>>`.
}

impl Default for InMemoryIdempotency {
    fn default() -> Self {
        Self {}
    }
}

#[async_trait]
impl IdempotencyStore for InMemoryIdempotency {
    async fn get(&self, _key: &str) -> Result<Option<CachedResponse>, CoreError> {
        Ok(None)
    }

    async fn put(
        &self,
        _key: &str,
        _response: CachedResponse,
        _ttl: Duration,
    ) -> Result<(), CoreError> {
        Ok(())
    }
}

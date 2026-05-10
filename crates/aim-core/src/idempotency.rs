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
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Cached response payload for an idempotency-key hit. Opaque blob —
/// the broker is responsible for serialising its full response shape.
#[derive(Clone, Debug, PartialEq, Eq)]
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
///
/// Expired entries are evicted lazily on read; no background sweeper.
/// For a long-running process with high churn, consider running a
/// periodic sweep — but this is iter-17a §rec-4 territory: the cache
/// only has to live for `ttl`, and reads naturally evict stale rows.
#[derive(Clone, Default)]
pub struct InMemoryIdempotency {
    inner: Arc<RwLock<HashMap<String, (CachedResponse, Instant)>>>,
}

impl InMemoryIdempotency {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently-cached entries (including expired-but-not-evicted).
    /// Test-only convenience.
    #[cfg(any(test, feature = "test-helpers"))]
    pub async fn len(&self) -> usize {
        self.inner.read().await.len()
    }

    /// `true` when no entries are currently cached.
    /// Test-only convenience.
    #[cfg(any(test, feature = "test-helpers"))]
    pub async fn is_empty(&self) -> bool {
        self.inner.read().await.is_empty()
    }
}

#[async_trait]
impl IdempotencyStore for InMemoryIdempotency {
    async fn get(&self, key: &str) -> Result<Option<CachedResponse>, CoreError> {
        // Fast path: read lock, check expiry inline.
        let now = Instant::now();
        {
            let guard = self.inner.read().await;
            if let Some((response, expires_at)) = guard.get(key) {
                if *expires_at > now {
                    return Ok(Some(response.clone()));
                }
            } else {
                return Ok(None);
            }
        }
        // Slow path: entry was present but expired — evict.
        let mut guard = self.inner.write().await;
        if let Some((_, expires_at)) = guard.get(key) {
            if *expires_at <= Instant::now() {
                guard.remove(key);
            }
        }
        Ok(None)
    }

    async fn put(
        &self,
        key: &str,
        response: CachedResponse,
        ttl: Duration,
    ) -> Result<(), CoreError> {
        let expires_at = Instant::now()
            .checked_add(ttl)
            .ok_or_else(|| CoreError::Idempotency("ttl overflows Instant".into()))?;
        let mut guard = self.inner.write().await;
        guard.insert(key.to_string(), (response, expires_at));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(body: &[u8]) -> CachedResponse {
        CachedResponse {
            status: 200,
            body: body.to_vec(),
        }
    }

    #[tokio::test]
    async fn miss_returns_none() {
        let store = InMemoryIdempotency::new();
        assert_eq!(store.get("absent").await.unwrap(), None);
    }

    #[tokio::test]
    async fn put_then_get_returns_cached() {
        let store = InMemoryIdempotency::new();
        let response = sample(b"hello");
        store
            .put("k1", response.clone(), Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(store.get("k1").await.unwrap(), Some(response));
    }

    #[tokio::test]
    async fn put_overwrites() {
        let store = InMemoryIdempotency::new();
        store
            .put("k1", sample(b"first"), Duration::from_secs(60))
            .await
            .unwrap();
        store
            .put("k1", sample(b"second"), Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(
            store.get("k1").await.unwrap().unwrap().body,
            b"second".to_vec()
        );
    }

    #[tokio::test]
    async fn expired_entries_are_evicted_on_read() {
        let store = InMemoryIdempotency::new();
        store
            .put("k1", sample(b"hello"), Duration::from_millis(1))
            .await
            .unwrap();
        // Wait past the TTL window.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(store.get("k1").await.unwrap(), None);
        // Eviction happened: cache should not retain the row.
        assert_eq!(store.len().await, 0);
    }

    #[tokio::test]
    async fn keys_are_namespaced() {
        let store = InMemoryIdempotency::new();
        store
            .put("k1", sample(b"a"), Duration::from_secs(60))
            .await
            .unwrap();
        store
            .put("k2", sample(b"b"), Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(store.get("k1").await.unwrap().unwrap().body, b"a".to_vec());
        assert_eq!(store.get("k2").await.unwrap().unwrap().body, b"b".to_vec());
    }

    #[tokio::test]
    async fn shared_clone_sees_same_data() {
        let a = InMemoryIdempotency::new();
        let b = a.clone();
        a.put("k1", sample(b"x"), Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(b.get("k1").await.unwrap().unwrap().body, b"x".to_vec());
    }
}

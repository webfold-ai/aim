//! Postgres-backed [`aim_core::IdempotencyStore`].
//!
//! The in-memory store (`aim_core::InMemoryIdempotency`) is fine for a
//! single instance, but a multi-replica AIM deployment needs a *shared*
//! idempotency cache so a client's retry hits the same cache regardless
//! of which replica handles it. This is that.
//!
//! Lives in `aim-broker` behind the crate's `postgres` feature (which
//! pulls in `sqlx`), not in `aim-core` — `aim-core` is deliberately
//! I/O-free by default.
//!
//! Schema: see `migrations/0001_idempotency.sql`. [`PostgresIdempotency::new`]
//! also runs an equivalent `CREATE … IF NOT EXISTS` bootstrap so the
//! store is usable without a separate migration step (a proper
//! migration runner is a Phase 5b / deploy-recipe concern).

use aim_core::{CachedResponse, CoreError, IdempotencyStore};
use async_trait::async_trait;
use sqlx::PgPool;
use std::time::Duration;

pub struct PostgresIdempotency {
    pool: PgPool,
}

impl PostgresIdempotency {
    /// Wrap an existing pool and ensure the `aim.idempotency` table
    /// exists.
    ///
    /// # Errors
    /// `CoreError::Idempotency` if the bootstrap DDL fails.
    pub async fn new(pool: PgPool) -> Result<Self, CoreError> {
        for stmt in [
            "CREATE SCHEMA IF NOT EXISTS aim",
            "CREATE TABLE IF NOT EXISTS aim.idempotency (\
                key text PRIMARY KEY, \
                status int NOT NULL, \
                body bytea NOT NULL, \
                expires_at timestamptz NOT NULL)",
            "CREATE INDEX IF NOT EXISTS idx_aim_idempotency_expires \
                ON aim.idempotency (expires_at)",
        ] {
            sqlx::query(stmt)
                .execute(&pool)
                .await
                .map_err(|e| CoreError::Idempotency(format!("bootstrap: {e}")))?;
        }
        Ok(Self { pool })
    }

    /// Connect to `database_url` and bootstrap. Convenience wrapper
    /// around [`PostgresIdempotency::new`].
    ///
    /// # Errors
    /// `CoreError::Idempotency` for connection or bootstrap failures.
    pub async fn connect(database_url: &str) -> Result<Self, CoreError> {
        let pool = PgPool::connect(database_url)
            .await
            .map_err(|e| CoreError::Idempotency(format!("connect: {e}")))?;
        Self::new(pool).await
    }

    /// Delete expired rows. Call periodically; the `get()` path ignores
    /// expired rows but does not delete them.
    ///
    /// # Errors
    /// `CoreError::Idempotency` if the delete fails.
    pub async fn sweep_expired(&self) -> Result<u64, CoreError> {
        let result = sqlx::query("DELETE FROM aim.idempotency WHERE expires_at <= now()")
            .execute(&self.pool)
            .await
            .map_err(|e| CoreError::Idempotency(format!("sweep: {e}")))?;
        Ok(result.rows_affected())
    }
}

#[async_trait]
impl IdempotencyStore for PostgresIdempotency {
    async fn get(&self, key: &str) -> Result<Option<CachedResponse>, CoreError> {
        let row: Option<(i32, Vec<u8>)> = sqlx::query_as(
            "SELECT status, body FROM aim.idempotency WHERE key = $1 AND expires_at > now()",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| CoreError::Idempotency(format!("get: {e}")))?;
        Ok(row.map(|(status, body)| CachedResponse {
            status: u16::try_from(status).unwrap_or_default(),
            body,
        }))
    }

    async fn put(
        &self,
        key: &str,
        response: CachedResponse,
        ttl: Duration,
    ) -> Result<(), CoreError> {
        // Compute the expiry in Rust and bind it as a timestamptz —
        // avoids Postgres interval-arithmetic syntax quirks.
        let ttl_secs = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
        let expires_at = chrono::Utc::now() + chrono::Duration::seconds(ttl_secs);
        sqlx::query(
            "INSERT INTO aim.idempotency (key, status, body, expires_at) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (key) DO UPDATE SET \
               status = EXCLUDED.status, \
               body = EXCLUDED.body, \
               expires_at = EXCLUDED.expires_at",
        )
        .bind(key)
        .bind(i32::from(response.status))
        .bind(&response.body)
        .bind(expires_at)
        .execute(&self.pool)
        .await
        .map_err(|e| CoreError::Idempotency(format!("put: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! These tests need a running Postgres reachable via `DATABASE_URL`
    //! (e.g. `postgres://aim:aim@localhost/aim_test`). They are
    //! `#[ignore]`'d by default so `cargo test --features postgres`
    //! passes without a DB; run them with
    //! `cargo test -p aim-broker --features postgres -- --ignored`
    //! against a throwaway database.
    use super::*;

    async fn pool_from_env() -> PgPool {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set for these tests");
        PgPool::connect(&url).await.expect("connect")
    }

    #[tokio::test]
    #[ignore = "needs a running Postgres via DATABASE_URL"]
    async fn put_get_roundtrip() {
        let store = PostgresIdempotency::new(pool_from_env().await).await.unwrap();
        let key = format!("test-key-{}", uuid::Uuid::new_v4());
        assert_eq!(store.get(&key).await.unwrap(), None);
        let resp = CachedResponse {
            status: 200,
            body: b"hello".to_vec(),
        };
        store
            .put(&key, resp.clone(), Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(store.get(&key).await.unwrap(), Some(resp));
    }

    #[tokio::test]
    #[ignore = "needs a running Postgres via DATABASE_URL"]
    async fn expired_rows_are_not_returned_and_sweep_removes_them() {
        let store = PostgresIdempotency::new(pool_from_env().await).await.unwrap();
        let key = format!("test-exp-{}", uuid::Uuid::new_v4());
        store
            .put(
                &key,
                CachedResponse {
                    status: 200,
                    body: b"x".to_vec(),
                },
                Duration::from_secs(0), // already expired
            )
            .await
            .unwrap();
        assert_eq!(store.get(&key).await.unwrap(), None);
        let removed = store.sweep_expired().await.unwrap();
        assert!(removed >= 1);
    }

    #[tokio::test]
    #[ignore = "needs a running Postgres via DATABASE_URL"]
    async fn put_overwrites() {
        let store = PostgresIdempotency::new(pool_from_env().await).await.unwrap();
        let key = format!("test-ow-{}", uuid::Uuid::new_v4());
        store
            .put(
                &key,
                CachedResponse {
                    status: 200,
                    body: b"first".to_vec(),
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        store
            .put(
                &key,
                CachedResponse {
                    status: 200,
                    body: b"second".to_vec(),
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert_eq!(store.get(&key).await.unwrap().unwrap().body, b"second".to_vec());
    }
}

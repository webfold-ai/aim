-- aim-broker — idempotency cache for the RFC 8693 token-exchange grant.
--
-- iter-17 §3 / iter-17a §rec-4: every POST /oauth/token request carries
-- an Idempotency-Key; the broker caches the response (success or error)
-- for ≥ 24h and returns it verbatim on replay. The same table also
-- holds short-TTL (≤5 min) `actor-jti:<jti>` sentinel rows for
-- actor-token replay defence (iter-17 §10) — status 0, empty body.
--
-- PostgresIdempotency::new() runs an equivalent CREATE … IF NOT EXISTS
-- bootstrap, so this file is the explicit-migration path for operators
-- who prefer `sqlx migrate run` over the in-process bootstrap.

CREATE SCHEMA IF NOT EXISTS aim;

CREATE TABLE IF NOT EXISTS aim.idempotency (
    key         text         PRIMARY KEY,
    status      int          NOT NULL,   -- HTTP status of the cached response; 0 = jti sentinel
    body        bytea        NOT NULL,   -- serialized response body; empty for jti sentinels
    expires_at  timestamptz  NOT NULL
);

-- Drives the periodic sweep (`DELETE … WHERE expires_at <= now()`).
-- The get() path already ignores expired rows; the sweep keeps the
-- table from growing unbounded.
CREATE INDEX IF NOT EXISTS idx_aim_idempotency_expires
    ON aim.idempotency (expires_at);

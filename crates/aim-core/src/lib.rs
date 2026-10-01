//! `aim-core` — primitives for AIM agent identity issuance.
//!
//! ## Surface (per docs/ARCHITECTURE.md)
//!
//! - [`KeyStore`] trait — load + access ES256 keys with `Zeroize` semantics
//! - [`Jwks`] — JWKS document builder + key rotation
//! - [`JwtSigner`] — ES256 JWT signing wrapping `jsonwebtoken::encode`
//! - [`Claims`] — strongly-typed JWT claim set
//! - [`ActChain`] — RFC 8693 §4.1.5 nested `act` builder + parser
//! - [`IdempotencyStore`] trait — TTL-bounded cache for `Idempotency-Key`
//! - [`CallerIdentity`] / [`ClientFamily`] / [`ProtocolHint`] / [`TransportHint`] —
//!   the agent-caller identity shape consumed by `conduit`, `syndesi`, and
//!   `ptyktos-coding-agent`. Header-driven (no I/O).
//! - [`AgentUsageEvent`] — the `ptyktos.agent_usage.v1` audit row; the
//!   wire contract for every agent-call observability sink (memoryfold,
//!   caretak erd, ClickHouse, OTel span attribute set).
//!
//! Default features build with no I/O. Storage backends (file, KMS,
//! Postgres-backed idempotency) live behind feature gates so a unit
//! test of `aim-core` does not pull in `sqlx` or filesystem deps.
//!
//! See `docs/ROADMAP.md` § Phase 1 for the implementation sequence.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

mod claims;
mod errors;
mod identity;
mod idempotency;
mod keystore;
mod schema;
mod signer;

pub use claims::{
    ActChain, ActChainWalker, Claims, DelegationStep, MayAct, Realm, MAX_TOKEN_TTL_SECONDS,
};
pub use errors::CoreError;
pub use identity::{
    CallerIdentity, ClientFamily, HeaderSource, ProtocolHint, ResolvedCaller, TransportHint,
    IDENTITY_HEADERS,
};
pub use idempotency::{CachedResponse, IdempotencyStore, InMemoryIdempotency};
pub use keystore::{FileKeyStore, Jwk, Jwks, KeyStore, Kid};
pub use schema::{
    shape_hash_from_bytes, shape_hash_from_value, AgentUsageEvent, ArgumentKey, DownstreamCall,
    EventError, EventStatus, PolicyDecision, AGENT_USAGE_SCHEMA_V1,
};
pub use signer::JwtSigner;

/// AIM-core crate version, set by Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

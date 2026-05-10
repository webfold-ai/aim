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
mod idempotency;
mod keystore;
mod signer;

pub use claims::{
    ActChain, ActChainWalker, Claims, DelegationStep, MayAct, Realm, MAX_TOKEN_TTL_SECONDS,
};
pub use errors::CoreError;
pub use idempotency::{CachedResponse, IdempotencyStore, InMemoryIdempotency};
pub use keystore::{FileKeyStore, Jwk, Jwks, KeyStore, Kid};
pub use signer::JwtSigner;

/// AIM-core crate version, set by Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

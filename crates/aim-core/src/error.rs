//! Error type for the iter-16b `aim-core` surface.
//!
//! In iter-16 (ferrousgate's `twn-aim-core`) the `Verify` variant
//! carried `gateway_identity_resolver::ResolveError`. iter-16b drops
//! that dep — AIM is standalone — so `Verify` now carries a plain
//! `String`. The wire (HTTP 401 body) is the contract; iter-17's
//! `RfcExchangeIssuer` populates the reason from its own validation
//! errors.

/// Top-level error type returned by the iter-16b traits + concrete impls.
#[derive(Debug, thiserror::Error)]
pub enum AimError {
    /// Token verification failed; the inner `String` carries the
    /// human-readable reason. Mapped to HTTP 401 by `aim-server`.
    #[error("token verification failed: {0}")]
    Verify(String),

    /// The requested operation is not implemented in iter-16b.
    /// `StubIssuer::issue` returns this variant pointing at the
    /// iter-17 spec path. Mapped to HTTP 501.
    #[error("issuance not implemented: see {spec}")]
    NotImplemented {
        /// Spec path (always a `&'static str` — no per-call formatting).
        spec: &'static str,
    },

    /// The pluggable [`crate::TokenStore`] reported a failure.
    /// Mapped to HTTP 500.
    #[error("token store unavailable: {0}")]
    Store(String),

    /// The caller's request shape was rejected before reaching the
    /// issuer / verifier (e.g. malformed JSON at the HTTP boundary).
    /// Mapped to HTTP 400 (or 401 when the verifier specifically
    /// returns this for a malformed token).
    #[error("invalid request: {0}")]
    InvalidRequest(String),
}

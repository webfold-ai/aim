//! `ptyktos-redact` — structured redaction for the Ptyktos agent
//! observability stack.
//!
//! Shared by `aim-core` (claim shaping for token-exchange audit),
//! `syndesi::threat` (universal threat scan in the prompt path), and
//! `conduit` (MCP tool argument redaction before hook-fire).
//!
//! ## Design
//!
//! Ptyktos standard-library control (per
//! `~/projects/ptyktos/drafts/agent-observability-stack/README.md`):
//!
//! - Redaction is **deterministic** — same input + same
//!   [`Redactor::seed`] → same `redaction_id`, same shape.
//! - Redaction is **shaped, not erased**. A redacted value is
//!   `{kind, shape_hash, bytes}`. The original value is replaced
//!   with the kind (`"email"`, `"secret:apikey"`, etc.) plus the
//!   SHA-256 thumbprint of the redacted text. The shape is preserved
//!   (length, key position) so a downstream consumer can render the
//!   redacted form meaningfully.
//! - Redaction is **fail-closed by default** for `secret:*` and
//!   `credential:*` kinds. A `Redactor` constructed without a `seed`
//!   refuses to redact those kinds (returns
//!   [`RedactionError::SeedRequired`]).
//! - The shape-hash is what audit rows are joined by (per the
//!   `ptyktos.agent_usage.v1` schema: `request_shape_hash`).
//!
//! ## Laws
//!
//! 1. `redact(redact(x)) == redact(x)` — redaction is idempotent.
//! 2. `shape_hash(redact(x)) == shape_hash(x)` — the shape survives.
//! 3. `redact(x)` never contains the original bytes — verified by
//!    the `secret_leakage` test in the unit-test module.
//!
//! ## What this crate does NOT do
//!
//! - Detection. This is the redactor, not the detector. Detectors
//!   live in `pii-svc` and `syndesi::threat` (the Universal Threat
//!   Scan, which already classifies secret / PII kinds at 1.3 µs).
//! - Persistence. Redacted values are in-memory only.
//! - Cardinality control. The shape-hash space is large (256-bit),
//!   so a redacted event column is fine on the audit table but not
//!   as a Prometheus label.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

mod classifier;
mod redactor;
mod shape;

pub use classifier::{ClassifiedSpan, Classifier, DefaultClassifier};
pub use redactor::{RedactError, Redacted, RedactionError, RedactionId, Redactor};
pub use shape::{Shape, ShapeHash};

/// One redaction kind. Closed enum (per `ptyktos.agent_usage.v1`
/// `argument_keys` cardinality rule).
///
/// `secret:*` and `credential:*` are fail-closed without a seed.
/// The rest redacts to `{kind, shape_hash, bytes}` deterministically.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RedactionKind {
    Email,
    Phone,
    AustralianAbn,
    AustralianTfn,
    AustralianMedicare,
    CreditCardLuhn,
    IpAddress,
    BearerToken,
    ApiKey,
    Password,
    AwsAccessKey,
    AwsSecretKey,
    PrivateKey,
    UrlWithSecret,
    /// Anything a custom classifier tagged. The kind string is the
    /// upstream classifier's tag — must already be redacted-shaped
    /// by the time it reaches this crate.
    Custom(String),
}

impl RedactionKind {
    /// `true` when this kind is a secret/credential that requires a
    /// redactor seed to redact (fail-closed default).
    #[must_use]
    pub fn requires_seed(&self) -> bool {
        matches!(
            self,
            Self::BearerToken
                | Self::ApiKey
                | Self::Password
                | Self::AwsAccessKey
                | Self::AwsSecretKey
                | Self::PrivateKey
                | Self::UrlWithSecret
        )
    }

    /// String label that replaces the value in the redacted form.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Email => "[email]".to_string(),
            Self::Phone => "[phone]".to_string(),
            Self::AustralianAbn => "[abn]".to_string(),
            Self::AustralianTfn => "[tfn]".to_string(),
            Self::AustralianMedicare => "[medicare]".to_string(),
            Self::CreditCardLuhn => "[credit-card]".to_string(),
            Self::IpAddress => "[ip]".to_string(),
            Self::BearerToken => "[bearer-token]".to_string(),
            Self::ApiKey => "[api-key]".to_string(),
            Self::Password => "[password]".to_string(),
            Self::AwsAccessKey => "[aws-access-key]".to_string(),
            Self::AwsSecretKey => "[aws-secret-key]".to_string(),
            Self::PrivateKey => "[private-key]".to_string(),
            Self::UrlWithSecret => "[url-with-secret]".to_string(),
            Self::Custom(s) => format!("[custom:{}]", s),
        }
    }
}

/// Ptyktos-redact crate version, set by Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

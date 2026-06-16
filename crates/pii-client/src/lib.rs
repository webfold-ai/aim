//! `pii-client` — async Rust SDK for [`pii-svc`].
//!
//! Thin wrapper over the two HTTP endpoints the service exposes:
//!
//! ```text
//! GET  /healthz                       -> 200  ok
//! POST /redact   { "text": "..." }    -> 200  { "redacted_text", "findings": [...] }
//! ```
//!
//! Re-exports [`RedactRequest`], [`RedactResponse`], and [`Finding`] from
//! [`pii_core`] so callers can pattern-match the same shapes the server emits.
//!
//! # Example
//!
//! ```text
//! let client = pii_client::Client::new("http://127.0.0.1:7780")?
//!     .with_token(std::env::var("PII_SVC_TOKEN").ok());
//!
//! let resp = client.redact("email jane.doe@example.com TFN 123456782").await?;
//! println!("{}", resp.redacted_text);
//! for f in &resp.findings {
//!     println!("{} [{}..{}] ({:.2})", f.entity_type, f.start, f.end, f.score);
//! }
//! ```
//!
//! See [`Client`] for the live, compiled example.
//!
//! With the `blocking` feature, the same API is mirrored under
//! [`blocking::Client`].
//!
//! [`pii-svc`]: https://github.com/sanguinehost/pii-svc

#![cfg_attr(docsrs, feature(doc_cfg))]

pub use pii_core::{Finding, RedactRequest, RedactResponse};

#[cfg(feature = "client")]
mod client_impl;
#[cfg(feature = "client")]
pub use client_impl::{Client, Error};

#[cfg(feature = "blocking")]
#[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
pub mod blocking;

/// The default redact path on the server (`POST {base}/redact`).
pub const REDACT_PATH: &str = "redact";

/// The default health path on the server (`GET {base}/healthz`).
pub const HEALTHZ_PATH: &str = "healthz";

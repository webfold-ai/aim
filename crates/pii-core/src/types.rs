//! Wire types — the pademelon PII-backend contract.
//!
//! ```text
//! POST /redact   body: { "text": "..." }
//! 200            { "redacted_text": "...", "findings": [ { "entity_type", "start", "end", "score" }, ... ] }
//! GET  /healthz  -> "ok"
//! ```
//!
//! `findings` offsets are byte offsets into the *original* `text`; `end` is exclusive.

use serde::{Deserialize, Serialize};

/// `POST /redact` request body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RedactRequest {
    /// The text to scan and redact.
    pub text: String,
}

/// `POST /redact` response body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RedactResponse {
    /// `text` with every detected span replaced by `[ENTITY_TYPE]`.
    pub redacted_text: String,
    /// One entry per detected span, sorted by `start`, non-overlapping.
    pub findings: Vec<Finding>,
}

/// One detected PII span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// e.g. `EMAIL_ADDRESS`, `AU_TFN`, `PERSON`.
    pub entity_type: String,
    /// Byte offset of the first byte of the span in the original text.
    pub start: usize,
    /// Byte offset one past the last byte of the span (exclusive).
    pub end: usize,
    /// Confidence in `[0.0, 1.0]` — `1.0` for checksum/regex hits, `~0.6` for NER hits.
    pub score: f32,
}

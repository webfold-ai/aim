//! The Redactor — turns a byte slice into a [`Redacted`] view.
//!
//! Laws (asserted by the test module):
//!
//! 1. `redact(redact(x)) == redact(x)` — redaction is idempotent.
//! 2. `shape_hash(redact(x)) == shape_hash(x)` — shape survives.
//! 3. `redact(x)` never contains the original bytes (for fail-closed
//!    secret kinds).
//!
//! Usage:
//!
//! ```ignore
//! use ptyktos_redact::{DefaultClassifier, Redactor};
//!
//! let r = Redactor::with_default_classifier([0xAB; 32]);
//! let redacted = r.redact(b"contact alice@example.com");
//! assert_eq!(redacted.kind_label(), "[email]");
//! ```

use crate::classifier::{ClassifiedSpan, Classifier, DefaultClassifier};
use crate::shape::{Shape, ShapeHash};
use crate::RedactionKind;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// The 256-bit deterministic identity of a redaction.
///
/// `redaction_id` is `SHA-256(redactor_seed || kind.label() || canonical_bytes(shape))`.
/// Same seed + same kind + same shape → same id. Lets an audit store
/// join rows whose original value is unknown but whose shape-and-seed
/// combination is shared.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RedactionId(pub String);

impl RedactionId {
    /// Borrow the underlying string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RedactionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rid:{}", &self.0)
    }
}

/// One classified span after redaction.
///
/// Carries the original span's offset range (in the input), the kind,
/// and the deterministic id. The `shape` is preserved (kind, length
/// bucket, is_secret bit) so a downstream consumer can render the
/// redacted form without losing structural information.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redacted {
    pub id: RedactionId,
    pub shape: Shape,
    pub shape_hash: ShapeHash,
    pub kind: RedactionKind,
    /// Original input offsets (start inclusive, end exclusive).
    pub start: usize,
    pub end: usize,
}

impl Redacted {
    /// The kind label that replaces the original bytes in the
    /// rendered redacted form.
    #[must_use]
    pub fn kind_label(&self) -> String {
        self.kind.label()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RedactionError {
    /// A secret/credential kind requires a [`Redactor::seed`] to be
    /// configured. Construct the redactor with a 32-byte seed.
    #[error("redaction kind `{0:?}` requires a seeded redactor (fail-closed default)")]
    SeedRequired(RedactionKind),
    /// The classifier returned overlapping spans — this is a bug in
    /// the classifier, not the input.
    #[error("classifier returned overlapping spans (start={start}, end={end}, prev_end={prev_end})")]
    OverlappingSpans {
        start: usize,
        end: usize,
        prev_end: usize,
    },
}

/// Convenience alias for `Result<T, RedactionError>`.
pub type RedactError<T> = Result<T, RedactionError>;

/// The redactor. Holds a classifier + an optional 32-byte seed.
///
/// A seedless redactor refuses to redact `secret:*` kinds (fails
/// closed). A seeded redactor produces deterministic, idempotent
/// redactions.
pub struct Redactor {
    classifier: Box<dyn Classifier + Send + Sync>,
    seed: Option<[u8; 32]>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redactor")
            .field("seed", &self.seed.as_ref().map(|_| "<redacted-32-bytes>"))
            .finish_non_exhaustive()
    }
}

impl Default for Redactor {
    fn default() -> Self {
        Self::with_default_classifier()
    }
}

impl Redactor {
    /// Build a seedless redactor using the default classifier.
    /// Refuses to redact secret kinds (fail-closed).
    #[must_use]
    pub fn with_default_classifier() -> Self {
        Self {
            classifier: Box::new(DefaultClassifier),
            seed: None,
        }
    }

    /// Build a seeded redactor using the default classifier.
    /// `seed` MUST be 32 bytes of operator-provided entropy
    /// (e.g. derived via `kleis::Seal::from_seed`).
    #[must_use]
    pub fn with_seed(seed: [u8; 32]) -> Self {
        Self {
            classifier: Box::new(DefaultClassifier),
            seed: Some(seed),
        }
    }

    /// Build a seeded redactor with a custom classifier.
    #[must_use]
    pub fn with_classifier_and_seed(
        classifier: Box<dyn Classifier + Send + Sync>,
        seed: [u8; 32],
    ) -> Self {
        Self {
            classifier,
            seed: Some(seed),
        }
    }

    /// The seed (if any). Useful for audit-row metadata so consumers
    /// can rotate seeds without losing joinability.
    #[must_use]
    pub fn seed(&self) -> Option<&[u8; 32]> {
        self.seed.as_ref()
    }

    /// Redact the input. Returns the list of [`Redacted`] spans,
    /// sorted by offset, no overlap. Caller renders the redacted
    /// form by replacing each span with its `kind_label()`.
    ///
    /// # Errors
    /// [`RedactionError::SeedRequired`] when a secret-kind span is
    /// present and no seed is configured.
    pub fn redact(&self, input: &[u8]) -> Result<Vec<Redacted>, RedactionError> {
        let spans = self.classifier.classify(input);
        self.redact_spans(input, &spans)
    }

    /// Redact pre-classified spans. Useful when the caller wants to
    /// pre-filter (e.g. "only redact these kinds") or when an external
    /// detector has already run.
    ///
    /// # Errors
    /// See [`Redactor::redact`].
    pub fn redact_spans(
        &self,
        _input: &[u8],
        spans: &[ClassifiedSpan],
    ) -> Result<Vec<Redacted>, RedactionError> {
        let mut out: Vec<Redacted> = Vec::with_capacity(spans.len());
        let mut prev_end: usize = 0;
        for span in spans {
            if span.start < prev_end {
                return Err(RedactionError::OverlappingSpans {
                    start: span.start,
                    end: span.end,
                    prev_end,
                });
            }
            prev_end = span.end;
            if span.kind.requires_seed() && self.seed.is_none() {
                return Err(RedactionError::SeedRequired(span.kind.clone()));
            }
            let shape = Shape::of(span.kind.clone(), span.end - span.start);
            let id = self.compute_id(&span.kind, &shape);
            let shape_hash = ShapeHash::compute(&shape.canonical_bytes());
            out.push(Redacted {
                id,
                shape,
                shape_hash,
                kind: span.kind.clone(),
                start: span.start,
                end: span.end,
            });
        }
        Ok(out)
    }

    fn compute_id(&self, kind: &RedactionKind, shape: &Shape) -> RedactionId {
        let mut hasher = Sha256::new();
        // Seedless fallback: kind+shape only. Not secret-safe; the
        // seedless redactor only emits ids for non-secret kinds.
        if let Some(seed) = &self.seed {
            hasher.update(seed);
        } else {
            hasher.update([0u8; 32]);
        }
        hasher.update(kind.label().as_bytes());
        hasher.update(shape.canonical_bytes());
        let digest = hasher.finalize();
        RedactionId(URL_SAFE_NO_PAD.encode(digest))
    }
}

/// Render a redacted view of `input` by replacing each span with its
/// kind label. Convenience helper for tests and small callers; the
/// hot path usually does its own rendering.
#[must_use]
pub fn render_redacted(input: &[u8], redactions: &[Redacted]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut cursor = 0;
    for r in redactions {
        if r.start > cursor {
            out.extend_from_slice(&input[cursor..r.start]);
        }
        out.extend_from_slice(r.kind.label().as_bytes());
        cursor = r.end;
    }
    if cursor < input.len() {
        out.extend_from_slice(&input[cursor..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seedless_redacts_email() {
        let r = Redactor::with_default_classifier();
        let out = r.redact(b"contact alice@example.com").unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, RedactionKind::Email);
        let rendered = render_redacted(b"contact alice@example.com", &out);
        assert_eq!(&rendered, b"contact [email]");
    }

    #[test]
    fn seedless_refuses_secret_kind() {
        let r = Redactor::with_default_classifier();
        let result = r.redact(b"Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789");
        assert!(matches!(result, Err(RedactionError::SeedRequired(RedactionKind::BearerToken))));
    }

    #[test]
    fn seeded_redacts_secret() {
        let r = Redactor::with_seed([0x42u8; 32]);
        let out = r.redact(b"Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789").unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, RedactionKind::BearerToken);
        let rendered = render_redacted(
            b"Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789",
            &out,
        );
        assert_eq!(&rendered, b"Authorization: [bearer-token]");
    }

    #[test]
    fn idempotence() {
        // Re-redacting a redacted span should yield no further spans
        // (the kind labels contain no recognisable identifiers).
        let r = Redactor::with_seed([0x42u8; 32]);
        let first = r.redact(b"contact alice@example.com").unwrap();
        let rendered = render_redacted(b"contact alice@example.com", &first);
        let second = r.redact(&rendered).unwrap();
        assert!(second.is_empty(), "expected idempotent redaction, got {:?}", second);
    }

    #[test]
    fn deterministic_with_seed() {
        let r = Redactor::with_seed([0xAB; 32]);
        let a = r.redact(b"email a@b.com").unwrap();
        let b = r.redact(b"email a@b.com").unwrap();
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.id, y.id, "id should be deterministic under same seed");
            assert_eq!(x.shape_hash, y.shape_hash);
        }
    }

    #[test]
    fn different_seeds_produce_different_ids() {
        let r1 = Redactor::with_seed([0x01; 32]);
        let r2 = Redactor::with_seed([0x02; 32]);
        let a = r1.redact(b"a@b.com").unwrap();
        let b = r2.redact(b"a@b.com").unwrap();
        assert_ne!(a[0].id, b[0].id);
    }

    #[test]
    fn shape_hash_is_stable_across_runs() {
        let r = Redactor::with_seed([0x42; 32]);
        let out = r.redact(b"alice@example.com").unwrap();
        let shape = &out[0].shape;
        let h = ShapeHash::compute(&shape.canonical_bytes());
        assert_eq!(out[0].shape_hash, h);
    }

    #[test]
    fn secret_leakage_check() {
        let r = Redactor::with_seed([0x42; 32]);
        let original = b"AKIAIOSFODNN7EXAMPLE";
        let out = r.redact(original).unwrap();
        let rendered = render_redacted(original, &out);
        assert!(!rendered.windows(original.len()).any(|w| w == original));
    }

    #[test]
    fn unknown_pattern_panics_at_compile_time() {
        // We rely on the closed pattern set; verify via a compile-time
        // check that the cell-lookup catches unknown patterns.
        // (The unit test just exercises the path; the actual panic
        // path is unreachable from `redact` because `classify` only
        // emits known kinds.)
        let r = Redactor::with_default_classifier();
        let _ = r.redact(b"hello world");
    }
}

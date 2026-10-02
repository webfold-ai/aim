//! Shape and shape-hash: the join key for `ptyktos.agent_usage.v1`.
//!
//! Two argument values with the same shape are joinable; the hash
//! space is large (SHA-256, base64url-encoded 256 bits) so it is not
//! safe as a Prometheus label — but it is a valid audit-row column
//! and a valid span attribute.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 256-bit SHA-256 thumbprint of a redacted value's structure.
///
/// Stored as base64url-no-pad; identical structure yields identical
/// hash. This is what joins two `ptyktos.agent_usage.v1` rows whose
/// argument values are unknown but whose shape is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShapeHash(pub String);

impl ShapeHash {
    /// Compute the shape-hash of a raw byte slice.
    #[must_use]
    pub fn compute(bytes: &[u8]) -> Self {
        let digest = Sha256::digest(bytes);
        Self(URL_SAFE_NO_PAD.encode(digest))
    }

    /// Borrow the underlying string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ShapeHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sha256:{}", &self.0)
    }
}

/// The structural shape of a redacted value.
///
/// Two `Shape`s with the same `kind` and same length-bucket are
/// considered equivalent for join purposes. We bucket lengths in
/// powers-of-two to keep cardinality bounded (one bucket per
/// log2 band: 0, 1, 2-3, 4-7, …, 1024-2047, 2048+).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Shape {
    pub kind: super::RedactionKind,
    pub length_bucket: u8,
    pub is_secret: bool,
}

impl Shape {
    /// Compute the shape of a value of `len` bytes for `kind`.
    #[must_use]
    pub fn of(kind: super::RedactionKind, len: usize) -> Self {
        let is_secret = kind.requires_seed();
        Self {
            kind,
            length_bucket: bucket(len),
            is_secret,
        }
    }

    /// Canonical bytes used as input to [`ShapeHash::compute`].
    /// `kind.label()` + bucket + is_secret byte — same input always
    /// produces the same hash.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(self.kind.label().as_bytes());
        out.push(b':');
        out.push(self.length_bucket);
        out.push(b':');
        out.push(if self.is_secret { b'1' } else { b'0' });
        out
    }
}

fn bucket(len: usize) -> u8 {
    // Power-of-two bucket (log2 floor). 1..=1 → 0, 2..=3 → 1,
    // 4..=7 → 2, 8..=15 → 3, 1024..=2047 → 10, 2048+ → 11, capped at
    // 15 (the 16 KB bucket).
    if len == 0 {
        return 0;
    }
    let n = (usize::BITS - len.leading_zeros() - 1) as u8;
    n.min(15)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RedactionKind;

    #[test]
    fn shape_hash_is_deterministic() {
        let a = ShapeHash::compute(b"hello");
        let b = ShapeHash::compute(b"hello");
        assert_eq!(a, b);
    }

    #[test]
    fn shape_hash_distinguishes_inputs() {
        let a = ShapeHash::compute(b"hello");
        let b = ShapeHash::compute(b"world");
        assert_ne!(a, b);
    }

    #[test]
    fn shape_display() {
        let h = ShapeHash::compute(b"x");
        let s = format!("{h}");
        assert!(s.starts_with("sha256:"));
    }

    #[test]
    fn bucket_corners() {
        assert_eq!(bucket(0), 0);
        assert_eq!(bucket(1), 0);
        assert_eq!(bucket(2), 1);
        assert_eq!(bucket(3), 1);
        assert_eq!(bucket(4), 2);
        assert_eq!(bucket(7), 2);
        assert_eq!(bucket(8), 3);
        assert_eq!(bucket(1023), 9);
        assert_eq!(bucket(1024), 10);
        assert_eq!(bucket(2047), 10);
        assert_eq!(bucket(2048), 11);
        assert_eq!(bucket(usize::MAX), 15);
    }

    #[test]
    fn shape_canonical_bytes_are_stable() {
        let s = Shape::of(RedactionKind::Email, 12);
        let a = s.canonical_bytes();
        let b = s.canonical_bytes();
        assert_eq!(a, b);
        assert!(a.starts_with(b"[email]:"));
    }

    #[test]
    fn shape_hash_of_shape_is_stable() {
        let s = Shape::of(RedactionKind::ApiKey, 40);
        let h1 = ShapeHash::compute(&s.canonical_bytes());
        let h2 = ShapeHash::compute(&s.canonical_bytes());
        assert_eq!(h1, h2);
    }
}

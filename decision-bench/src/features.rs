//! Common featurization primitives — re-implemented locally to keep
//! the bench self-contained (no Ptyktos transitive-dep conflicts).
//!
//! - `fnv1a32` — FNV-1a-32 hash, byte-identical to `guardfold::guard::fnv1a32`.
//! - `Sketch` — sorted-deduped set of FNV-1a-32 word-trigram hashes, same
//!   shape as `guardfold::guard::Sketch`.
//! - `jaccard_distance` — same formula as `guardfold::guard::jaccard_distance`.
//!
//! The bytes going in and the numbers coming out are bit-identical to
//! guardfold's. A row featurized here and a row featurized in guardfold
//! land on the same hash set.

use serde::{Deserialize, Serialize};

/// FNV-1a-32, byte-identical to `guardfold::guard::fnv1a32`.
#[inline]
pub fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Word-level tokenization, same rule as `guardfold::guard::words`
/// (lowercase, split on non-alphanumeric).
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            cur.extend(ch.to_lowercase());
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Hashed-trigram sketch, same shape as `guardfold::guard::Sketch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sketch(pub Vec<u32>);

impl Sketch {
    pub fn of(text: &str) -> Self {
        let toks = words(text);
        let mut hashes: Vec<u32> = if toks.len() >= 3 {
            toks.windows(3)
                .map(|w| {
                    let mut buf = [0u8; 24];
                    let bytes = w.join(" ").into_bytes();
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    fnv1a32(&buf[..n])
                })
                .collect()
        } else {
            // Fall back to byte-level hashing for very short inputs.
            text.as_bytes()
                .iter()
                .map(|&b| fnv1a32(&[b]))
                .collect()
        };
        hashes.sort_unstable();
        hashes.dedup();
        Sketch(hashes)
    }

    pub fn hashes(&self) -> &[u32] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Jaccard distance between two sketches, same formula as
/// `guardfold::guard::jaccard_distance`. Returns a value in `[0, 1]`.
pub fn jaccard_distance(a: &Sketch, b: &Sketch) -> f64 {
    if a.0.is_empty() && b.0.is_empty() {
        return 0.0;
    }
    let mut i = 0;
    let mut j = 0;
    let mut intersection = 0usize;
    let mut union = 0usize;
    while i < a.0.len() && j < b.0.len() {
        match a.0[i].cmp(&b.0[j]) {
            std::cmp::Ordering::Equal => {
                intersection += 1;
                union += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => {
                union += 1;
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                union += 1;
                j += 1;
            }
        }
    }
    union += a.0.len() - i + b.0.len() - j;
    if union == 0 {
        0.0
    } else {
        1.0 - (intersection as f64 / union as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_matches_known_vector() {
        // FNV-1a-32("foobar") = 0xbf9cf968.
        let h = fnv1a32(b"foobar");
        assert_eq!(h, 0xbf9c_f968);
    }

    #[test]
    fn jaccard_identical_is_zero() {
        let s = Sketch::of("the quick brown fox jumps over the lazy dog");
        assert!((jaccard_distance(&s, &s)).abs() < 1e-9);
    }

    #[test]
    fn jaccard_disjoint_is_one() {
        let a = Sketch::of("alpha beta gamma delta");
        let b = Sketch::of("completely unrelated tokens zeta eta theta");
        assert!(jaccard_distance(&a, &b) > 0.9);
    }
}

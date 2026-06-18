//! Pass 3 — deterministic identity denylist.
//!
//! Operator-supplied literal terms (people's names, usernames, hostnames) → typed spans, score
//! `1.0`. This closes the gap the regex/checksum and NER passes leave: a known person's *bare*
//! given/family name or a handle (`ctown`, `acme-prod`) is not a structured token and the NER model
//! misses informal mentions, yet in a known corpus it is high-confidence PII.
//!
//! The service ships with an **empty** list — it stays generic. Terms are loaded at startup from:
//!   * `PII_IDENTITY_FILE` — one `term<TAB>ENTITY_TYPE` per line (`ENTITY_TYPE` defaults to
//!     `PERSON`; blank lines and `#` comments ignored), or
//!   * `PII_IDENTITY_TERMS` — `;`-separated `term=ENTITY_TYPE` items.
//!
//! Matching is **ASCII-case-insensitive** and **whole-word** (`\b…\b`). Overlaps (e.g. `Clay`
//! inside `Clay Townsend`) are resolved by [`crate::merge::merge_spans`] — the longer span wins.
//! Zero-dependency: a literal-membership scan, not a regex (the terms are literals, not patterns).

use crate::merge::Span;

/// A denylist: lowercased literal terms grouped by entity type (no regex — literal membership).
pub struct IdentityList {
    by_type: Vec<(String, Vec<Vec<u8>>)>,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl IdentityList {
    /// Compile from `(term, entity_type)` pairs. Returns `None` if no usable term is given.
    #[must_use]
    pub fn from_terms(terms: &[(String, String)]) -> Option<Self> {
        use std::collections::BTreeMap;
        let mut groups: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::new();
        for (term, ety) in terms {
            let t = term.trim();
            let e = ety.trim();
            if t.is_empty() || e.is_empty() {
                continue;
            }
            groups
                .entry(e.to_string())
                .or_default()
                .push(t.bytes().map(|b| b.to_ascii_lowercase()).collect());
        }
        let mut by_type = Vec::new();
        for (ety, mut lits) in groups {
            lits.sort();
            lits.dedup();
            by_type.push((ety, lits));
        }
        if by_type.is_empty() {
            None
        } else {
            Some(Self { by_type })
        }
    }

    /// Load from `PII_IDENTITY_FILE` and/or `PII_IDENTITY_TERMS`. `None` if neither yields a term.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let mut terms: Vec<(String, String)> = Vec::new();
        if let Ok(path) = std::env::var("PII_IDENTITY_FILE") {
            match std::fs::read_to_string(&path) {
                Ok(content) => {
                    for line in content.lines() {
                        let line = line.trim();
                        if line.is_empty() || line.starts_with('#') {
                            continue;
                        }
                        let (term, ety) = line
                            .split_once('\t')
                            .map_or((line, "PERSON"), |(t, e)| (t.trim(), e.trim()));
                        terms.push((term.to_string(), ety.to_string()));
                    }
                }
                Err(e) => {
                    tracing::warn!(path = %path, error = %e, "PII_IDENTITY_FILE set but unreadable");
                }
            }
        }
        if let Ok(s) = std::env::var("PII_IDENTITY_TERMS") {
            for item in s.split(';') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let (term, ety) = item
                    .split_once('=')
                    .map_or((item, "PERSON"), |(t, e)| (t.trim(), e.trim()));
                terms.push((term.to_string(), ety.to_string()));
            }
        }
        Self::from_terms(&terms)
    }

    /// Number of compiled entity-type groups (for logging/diagnostics).
    #[must_use]
    pub fn group_count(&self) -> usize {
        self.by_type.len()
    }

    /// Emit a span for every whole-word, ASCII-case-insensitive match of any denylisted term.
    #[must_use]
    pub fn scan(&self, text: &str) -> Vec<Span> {
        let raw = text.as_bytes();
        // ASCII-lowercase copy (byte-length preserving, so spans are valid in the original)
        let low: Vec<u8> = raw.iter().map(u8::to_ascii_lowercase).collect();
        let n = low.len();
        let mut out = Vec::new();
        for (ety, lits) in &self.by_type {
            for term in lits {
                if term.is_empty() || term.len() > n {
                    continue;
                }
                let mut i = 0;
                while i + term.len() <= n {
                    if &low[i..i + term.len()] == term.as_slice() {
                        let e = i + term.len();
                        let wb_start = i == 0 || !is_word(low[i - 1]);
                        let wb_end = e == n || !is_word(low[e]);
                        if wb_start && wb_end {
                            out.push(Span::owned(ety.clone(), i, e, 1.0));
                            i = e;
                            continue;
                        }
                    }
                    i += 1;
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::merge::{apply, merge_spans};

    fn list() -> IdentityList {
        IdentityList::from_terms(&[
            ("Clay Townsend".into(), "PERSON".into()),
            ("Clay".into(), "PERSON".into()),
            ("Townsend".into(), "PERSON".into()),
            ("ctown".into(), "USERNAME".into()),
        ])
        .expect("test terms are non-empty so from_terms must return Some")
    }

    #[test]
    fn redacts_bare_name_case_insensitively() {
        let text = "Great question, Clay. ask CLAY or townsend later.";
        let red = apply(text, &merge_spans(list().scan(text), text.len()));
        assert!(!red.to_lowercase().contains("clay"));
        assert!(!red.to_lowercase().contains("townsend"));
        assert_eq!(red.matches("[PERSON]").count(), 3);
    }

    #[test]
    fn full_name_wins_over_parts_on_overlap() {
        let text = "from Clay Townsend";
        let red = apply(text, &merge_spans(list().scan(text), text.len()));
        assert_eq!(red, "from [PERSON]"); // one span, not "[PERSON] [PERSON]"
    }

    #[test]
    fn username_typed_separately_and_word_bounded() {
        let text = "user ctown logged in; downtown is fine";
        let red = apply(text, &merge_spans(list().scan(text), text.len()));
        assert!(red.contains("[USERNAME]"));
        assert!(red.contains("downtown")); // \b prevents matching inside 'downtown'
    }

    #[test]
    fn empty_list_is_none() {
        assert!(IdentityList::from_terms(&[]).is_none());
        assert!(IdentityList::from_terms(&[("  ".into(), "PERSON".into())]).is_none());
    }
}

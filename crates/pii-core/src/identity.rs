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
//! Matching is **case-insensitive** and **whole-word** (`\b…\b`). Overlaps (e.g. `Clay` inside
//! `Clay Townsend`) are resolved by [`crate::merge::merge_spans`] — the longer span wins.

use regex::Regex;

use crate::merge::Span;

/// A compiled denylist: one regex per entity type (terms within a type OR-ed together).
pub struct IdentityList {
    by_type: Vec<(String, Regex)>,
}

impl IdentityList {
    /// Compile from `(term, entity_type)` pairs. Returns `None` if no usable term is given.
    #[must_use]
    pub fn from_terms(terms: &[(String, String)]) -> Option<Self> {
        use std::collections::BTreeMap;
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (term, ety) in terms {
            let t = term.trim();
            let e = ety.trim();
            if t.is_empty() || e.is_empty() {
                continue;
            }
            groups
                .entry(e.to_string())
                .or_default()
                .push(regex::escape(t));
        }
        let mut by_type = Vec::new();
        for (ety, mut escs) in groups {
            // longest-first so a multi-word alternative is preferred at a shared start
            escs.sort_by_key(|s| std::cmp::Reverse(s.len()));
            escs.dedup();
            let pat = format!(r"(?i)\b(?:{})\b", escs.join("|"));
            match Regex::new(&pat) {
                Ok(re) => by_type.push((ety, re)),
                Err(e) => {
                    tracing::warn!(entity_type = %ety, error = %e, "identity denylist regex failed to compile — skipping this type");
                }
            }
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

    /// Emit a span for every whole-word, case-insensitive match of any denylisted term.
    #[must_use]
    pub fn scan(&self, text: &str) -> Vec<Span> {
        let mut out = Vec::new();
        for (ety, re) in &self.by_type {
            for m in re.find_iter(text) {
                out.push(Span::owned(ety.clone(), m.start(), m.end(), 1.0));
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

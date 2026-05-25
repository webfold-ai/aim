//! Pass 1b — deterministic secret / credential detection (high-confidence, score `1.0`).
//!
//! The regex/checksum pass covers identifiers (email, IP, phone, card, AU-IDs); this covers
//! **credentials**, which are the highest-risk leak in code/chat corpora:
//!   * **PEM private-key blocks** → `PRIVATE_KEY`
//!   * **provider API-key prefixes** (`sk-ant-`, `sk-`, `github_pat_`, `gh[pousr]_`, `AKIA/ASIA`,
//!     `AIza`, `xox[baprs]-`, `[rsp]k_(live|test)_`) → `API_KEY`
//!   * **JWTs** (`eyJ….eyJ….sig`) → `JWT`
//!   * **`keyword = VALUE` credential assignments** (password/secret/token/api-key/…) → `SECRET`
//!     (only the *value* span; the keyword stays). The `[:=]` requirement avoids prose false hits.

use std::sync::OnceLock;

use regex::Regex;

use crate::merge::Span;

struct Pats {
    pem: Regex,
    keys: Vec<(&'static str, Regex)>,
    assign: Regex,
}

fn pats() -> Option<&'static Pats> {
    static P: OnceLock<Option<Pats>> = OnceLock::new();
    P.get_or_init(|| {
        Some(Pats {
            pem: Regex::new(r"-----BEGIN [A-Z0-9 ]+?-----[\s\S]*?-----END [A-Z0-9 ]+?-----").ok()?,
            keys: vec![
                ("API_KEY", Regex::new(r"sk-ant-[A-Za-z0-9\-]{20,}").ok()?),
                ("API_KEY", Regex::new(r"\bsk-[A-Za-z0-9]{20,}\b").ok()?),
                ("API_KEY", Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{20,}").ok()?),
                ("API_KEY", Regex::new(r"\bgh[posru]_[A-Za-z0-9]{20,}\b").ok()?),
                ("API_KEY", Regex::new(r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b").ok()?),
                ("API_KEY", Regex::new(r"\bAIza[0-9A-Za-z\-_]{20,}\b").ok()?),
                ("API_KEY", Regex::new(r"\bxox[baprs]-[A-Za-z0-9\-]{10,}").ok()?),
                (
                    "API_KEY",
                    Regex::new(r"\b[rsp]k_(?:live|test)_[A-Za-z0-9]{20,}\b").ok()?,
                ),
                (
                    "JWT",
                    Regex::new(r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b")
                        .ok()?,
                ),
            ],
            // keyword (possibly embedded in an identifier) then `:`/`=` then the value to redact.
            assign: Regex::new(
                r#"(?i)[A-Za-z0-9_\-]*(?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|client[_-]?secret|private[_-]?key)[A-Za-z0-9_\-]*\s*[:=]\s*["']?([^\s"'<>]{6,})"#,
            )
            .ok()?,
        })
    })
    .as_ref()
}

/// Scan `text` for credentials, returning a [`Span`] per hit (score `1.0`).
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let Some(p) = pats() else {
        tracing::error!("PII secret patterns failed to compile — secret pass disabled");
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in p.pem.find_iter(text) {
        out.push(Span::at("PRIVATE_KEY", m.start(), m.end(), 1.0));
    }
    for (ty, re) in &p.keys {
        for m in re.find_iter(text) {
            out.push(Span::at(ty, m.start(), m.end(), 1.0));
        }
    }
    for c in p.assign.captures_iter(text) {
        if let Some(v) = c.get(1) {
            out.push(Span::at("SECRET", v.start(), v.end(), 1.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::{apply, merge_spans};

    fn red(text: &str) -> String {
        apply(text, &merge_spans(scan(text), text.len()))
    }

    #[test]
    fn anthropic_and_github_keys() {
        let t = "key sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA and ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00";
        let r = red(t);
        assert!(!r.contains("sk-ant-api03-A"));
        assert!(!r.contains("ghp_A"));
        assert_eq!(r.matches("[API_KEY]").count(), 2);
    }

    #[test]
    fn pem_block() {
        let t = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXkt\n-----END OPENSSH PRIVATE KEY-----";
        assert_eq!(red(t), "[PRIVATE_KEY]");
    }

    #[test]
    fn jwt() {
        let t = "tok eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w end";
        assert!(red(t).contains("[JWT]"));
    }

    #[test]
    fn keyword_assignment_redacts_value_not_keyword() {
        let t = "DB_PASSWORD=hunter2supersecret\napi_key: \"abcdef123456\"";
        let r = red(t);
        assert!(!r.contains("hunter2supersecret"));
        assert!(!r.contains("abcdef123456"));
        assert!(r.contains("DB_PASSWORD=[SECRET]"));
    }

    #[test]
    fn prose_with_secret_word_is_not_redacted() {
        // no `:`/`=` after the keyword -> not a credential assignment
        let t = "the secret to success is persistence";
        assert_eq!(red(t), t);
    }
}

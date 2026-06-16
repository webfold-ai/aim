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
    url_cred: Regex,
    assign: Regex,
}

fn pats() -> Option<&'static Pats> {
    static P: OnceLock<Option<Pats>> = OnceLock::new();
    P.get_or_init(|| {
        // Provider credential prefixes — the high-value subset of trufflehog/rusty-hog/gitleaks
        // detectors that match on shape alone (no live verification). Anchored/bounded to limit
        // false positives. Each ⇒ `API_KEY`.
        let key = |re: &str| Regex::new(re).map(|r| ("API_KEY", r));
        Some(Pats {
            pem: Regex::new(r"-----BEGIN [A-Z0-9 ]+?-----[\s\S]*?-----END [A-Z0-9 ]+?-----").ok()?,
            keys: vec![
                key(r"sk-ant-[A-Za-z0-9\-]{20,}").ok()?,                 // Anthropic
                key(r"\bsk-(?:proj-)?[A-Za-z0-9_\-]{20,}").ok()?,        // OpenAI (incl. project)
                key(r"\bgithub_pat_[A-Za-z0-9_]{20,}").ok()?,            // GitHub fine-grained PAT
                key(r"\bgh[posru]_[A-Za-z0-9]{20,}\b").ok()?,            // GitHub classic/oauth/server
                key(r"\bglpat-[A-Za-z0-9_\-]{20,}").ok()?,              // GitLab PAT
                key(r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b").ok()?,            // AWS access key id
                key(r"\bAIza[0-9A-Za-z\-_]{20,}\b").ok()?,              // Google API key
                key(r"\bya29\.[0-9A-Za-z\-_]{20,}").ok()?,              // Google OAuth token
                key(r"\bxox[baprse]-[A-Za-z0-9\-]{10,}").ok()?,         // Slack token
                key(r"https://hooks\.slack\.com/services/[A-Za-z0-9/]{20,}").ok()?, // Slack webhook
                key(r"\b[rsp]k_(?:live|test)_[A-Za-z0-9]{20,}\b").ok()?, // Stripe
                key(r"\bsh(?:pat|pss|pca|ppa)_[a-fA-F0-9]{32}\b").ok()?, // Shopify
                key(r"\bSG\.[A-Za-z0-9_\-]{22}\.[A-Za-z0-9_\-]{43}\b").ok()?, // SendGrid
                key(r"\bSK[a-f0-9]{32}\b").ok()?,                       // Twilio API key
                key(r"\bkey-[a-f0-9]{32}\b").ok()?,                     // Mailgun
                key(r"\b[a-f0-9]{32}-us[0-9]{1,2}\b").ok()?,            // Mailchimp
                key(r"\bdop_v1_[a-f0-9]{64}\b").ok()?,                  // DigitalOcean
                key(r"\bhf_[A-Za-z0-9]{30,}\b").ok()?,                  // Hugging Face
                key(r"\bnpm_[A-Za-z0-9]{36}\b").ok()?,                  // npm
                key(r"\bpypi-AgEI[A-Za-z0-9_\-]{50,}").ok()?,           // PyPI upload token
                key(r"\bdckr_pat_[A-Za-z0-9_\-]{20,}").ok()?,          // Docker Hub PAT
                key(r"\b\d{8,10}:[A-Za-z0-9_\-]{35}\b").ok()?,         // Telegram bot token
                key(r"https://discord(?:app)?\.com/api/webhooks/[0-9]+/[A-Za-z0-9_\-]+").ok()?, // Discord webhook
                ("JWT", Regex::new(r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b").ok()?),
            ],
            // password inside a connection string / basic-auth URL: scheme://user:PASS@host
            url_cred: Regex::new(
                r"(?i)\b[a-z][a-z0-9+.\-]*://[^:/\s@]+:([^@\s/]{3,})@",
            )
            .ok()?,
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
    for c in p.url_cred.captures_iter(text) {
        if let Some(v) = c.get(1) {
            out.push(Span::at("SECRET", v.start(), v.end(), 1.0)); // password in a connection-string URL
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
        let t =
            "key sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA and ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00";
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

    #[test]
    fn provider_prefixes_gitlab_sendgrid_hf() {
        // exact lengths: GitLab body ≥20, SendGrid 22.43, HF ≥30
        let t = format!(
            "glpat-{} and SG.{}.{} and hf_{}",
            "a".repeat(20),
            "b".repeat(22),
            "c".repeat(43),
            "d".repeat(30)
        );
        let r = red(&t);
        assert_eq!(r.matches("[API_KEY]").count(), 3, "got: {r}");
    }

    #[test]
    fn connection_string_password_redacted() {
        let t = "DATABASE_URL=postgres://app:s3cr3tpw@db.internal:5432/prod";
        let r = red(t);
        assert!(!r.contains("s3cr3tpw"));
        assert!(r.contains("postgres://app:[SECRET]@db.internal"));
    }
}

//! Pass 1b — deterministic secret / credential detection (high-confidence, score `1.0`).
//!
//! The regex/checksum pass covers identifiers (email, IP, phone, card, AU-IDs); this covers
//! **credentials**, which are the highest-risk leak in code/chat corpora:
//!   * **PEM private-key blocks** → `PRIVATE_KEY`
//!   * **provider API-key prefixes** (`sk-ant-`, `sk-`, `github_pat_`, `gh[pousr]_`, `AKIA/ASIA`,
//!     `AIza`, `xox[baprs]-`, `[rsp]k_(live|test)_`) → `API_KEY`
//!   * **JWTs** (`eyJ….eyJ….sig`) → `JWT`
//!   * **`keyword = VALUE` credential assignments** (password/secret/token/api-key/…) → `SECRET`
//!     (only the *value* span; the keyword stays).
//!
//! Zero-dependency: provider prefixes are `tmatch` patterns (the in-tree regex-syntax engine); the
//! PEM block, the connection-string password, and the `keyword=value` assignment use direct byte
//! validators — `regex` captures collapsed to a forward/backward scan.

use std::sync::OnceLock;

use crate::merge::Span;
use crate::tmatch::Regex;

/// The compiled credential matcher: ONE combined pattern over every provider prefix **and** the JWT
/// shape, plus the per-alternative entity type. `kinds[alt] = "API_KEY" | "JWT"` — the dense-array
/// dispatch (`HashTrinity.lean`'s B/Map face on an array carrier), indexed by the alternative index
/// the engine hands back from [`Regex::find_iter_tagged`]. The whole set rides a *single* prefiltered
/// stream pass (one `lit_seen`/`lit_map` membership GET per byte), not one scan per provider.
struct Pats {
    re: Regex,
    kinds: Vec<&'static str>,
}

/// Provider credential prefixes — shape-only (no live verification), all ⇒ `API_KEY`. Joined into
/// ONE top-level alternation (none contains a `|`, so the join order is the alternative order, which
/// is the dispatch key). `(?:a|b)` groups are written as alternatives; `(?:x)?` optionals are
/// absorbed into the trailing class where the chars overlap.
const API_PATTERNS: &[&str] = &[
    r"sk-ant-[A-Za-z0-9\-]{20,}",                                  // Anthropic
    r"\bsk-[A-Za-z0-9_\-]{20,}",                                   // OpenAI (incl. sk-proj-)
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",                            // GitHub fine-grained PAT
    r"\bgh[posru]_[A-Za-z0-9]{20,}\b",                           // GitHub classic/oauth/server
    r"\bglpat-[A-Za-z0-9_\-]{20,}",                              // GitLab PAT
    r"\bAKIA[A-Z0-9]{16}\b",                                     // AWS access key id
    r"\bASIA[A-Z0-9]{16}\b",                                     // AWS temp access key id
    r"\bAIza[0-9A-Za-z\-_]{20,}\b",                             // Google API key
    r"\bya29\.[0-9A-Za-z\-_]{20,}",                            // Google OAuth token
    r"\bxox[baprse]-[A-Za-z0-9\-]{10,}",                        // Slack token
    r"https://hooks\.slack\.com/services/[A-Za-z0-9/]{20,}",   // Slack webhook
    r"\brk_live_[A-Za-z0-9]{20,}\b",                           // Stripe (restricted/live)
    r"\bsk_live_[A-Za-z0-9]{20,}\b",
    r"\bpk_live_[A-Za-z0-9]{20,}\b",
    r"\brk_test_[A-Za-z0-9]{20,}\b",
    r"\bsk_test_[A-Za-z0-9]{20,}\b",
    r"\bpk_test_[A-Za-z0-9]{20,}\b",
    r"\bshpat_[a-fA-F0-9]{32}\b",                              // Shopify
    r"\bshpss_[a-fA-F0-9]{32}\b",
    r"\bshpca_[a-fA-F0-9]{32}\b",
    r"\bshppa_[a-fA-F0-9]{32}\b",
    r"\bSG\.[A-Za-z0-9_\-]{22}\.[A-Za-z0-9_\-]{43}\b",         // SendGrid
    r"\bSK[a-f0-9]{32}\b",                                     // Twilio API key
    r"\bkey-[a-f0-9]{32}\b",                                   // Mailgun
    r"\b[a-f0-9]{32}-us[0-9]{1,2}\b",                          // Mailchimp
    r"\bdop_v1_[a-f0-9]{64}\b",                                // DigitalOcean
    r"\bhf_[A-Za-z0-9]{30,}\b",                                // Hugging Face
    r"\bnpm_[A-Za-z0-9]{36}\b",                                // npm
    r"\bpypi-AgEI[A-Za-z0-9_\-]{50,}",                         // PyPI upload token
    r"\bdckr_pat_[A-Za-z0-9_\-]{20,}",                         // Docker Hub PAT
    r"\b\d{8,10}:[A-Za-z0-9_\-]{35}\b",                        // Telegram bot token
    r"https://discord\.com/api/webhooks/[0-9]+/[A-Za-z0-9_\-]+",     // Discord webhook
    r"https://discordapp\.com/api/webhooks/[0-9]+/[A-Za-z0-9_\-]+",
];

/// JWT (`eyJ….eyJ….sig`) — the one non-`API_KEY` alternative; appended last, so its index is
/// `API_PATTERNS.len()`. No internal `|`, so it stays a single alternative.
const JWT_PATTERN: &str =
    r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b";

fn pats() -> Option<&'static Pats> {
    static P: OnceLock<Option<Pats>> = OnceLock::new();
    P.get_or_init(|| {
        // ONE combined alternation: every provider prefix, then JWT. The join order is the alt order.
        let mut combined = API_PATTERNS.join("|");
        combined.push('|');
        combined.push_str(JWT_PATTERN);
        let re = Regex::new(&combined).ok()?;
        let mut kinds: Vec<&'static str> = vec!["API_KEY"; API_PATTERNS.len()];
        kinds.push("JWT");
        Some(Pats { re, kinds })
    })
    .as_ref()
}

/// substring search for `needle` in `h` at or after `from`.
fn find_sub(h: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from + needle.len() > h.len() {
        return None;
    }
    h[from..].windows(needle.len()).position(|w| w == needle).map(|p| from + p)
}

/// PEM blocks: `-----BEGIN <type>----- … -----END <type>-----` (the non-greedy regex, collapsed).
fn pem_blocks(t: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(b) = find_sub(t, b"-----BEGIN ", i) {
        if let Some(e) = find_sub(t, b"-----END ", b + 11) {
            if let Some(c) = find_sub(t, b"-----", e + 9) {
                out.push((b, c + 5));
                i = c + 5;
                continue;
            }
        }
        i = b + 11;
    }
    out
}

/// connection-string / basic-auth password: `scheme://user:PASS@host` → the PASS span (≥3 bytes,
/// none of `@`/whitespace/`/`). The `(?i)` regex's capture group, as a direct scan.
fn url_cred_values(t: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(q) = find_sub(t, b"://", i) {
        let user = q + 3;
        // user = [^:/\s@]+ ; then ':' ; then PASS = [^@\s/]{3,} ; then '@'
        let mut j = user;
        while j < t.len() && !matches!(t[j], b':' | b'/' | b'@' | b' ' | b'\t' | b'\n' | b'\r') {
            j += 1;
        }
        if j > user && j < t.len() && t[j] == b':' {
            let ps = j + 1;
            let mut k = ps;
            while k < t.len() && !matches!(t[k], b'@' | b'/' | b' ' | b'\t' | b'\n' | b'\r') {
                k += 1;
            }
            if k < t.len() && t[k] == b'@' && k - ps >= 3 {
                out.push((ps, k));
            }
        }
        i = q + 3;
    }
    out
}

const KW: &[&[u8]] = &[
    b"password", b"passwd", b"pwd", b"secret", b"token", b"apikey", b"api_key", b"api-key",
    b"accesskey", b"access_key", b"access-key", b"clientsecret", b"client_secret", b"client-secret",
    b"privatekey", b"private_key", b"private-key",
];

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// `keyword[:=]value` credential assignments → the VALUE span (≥6 bytes). Case-insensitive; the
/// keyword may be embedded in an identifier (`DB_PASSWORD`). Returns the value span; keyword stays.
fn assign_values(t: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for p in 0..t.len() {
        if t[p] != b':' && t[p] != b'=' {
            continue;
        }
        // backward: skip whitespace, then take the identifier token ending there
        let mut e = p;
        while e > 0 && matches!(t[e - 1], b' ' | b'\t') {
            e -= 1;
        }
        let mut s = e;
        while s > 0 && is_ident(t[s - 1]) {
            s -= 1;
        }
        if s == e {
            continue;
        }
        let token: Vec<u8> = t[s..e].iter().map(u8::to_ascii_lowercase).collect();
        if !KW.iter().any(|k| token.windows(k.len()).any(|w| w == *k)) {
            continue;
        }
        // forward: skip ws, optional one quote, then [^\s"'<>]{6,}
        let mut v = p + 1;
        while v < t.len() && matches!(t[v], b' ' | b'\t') {
            v += 1;
        }
        if v < t.len() && (t[v] == b'"' || t[v] == b'\'') {
            v += 1;
        }
        let vs = v;
        while v < t.len() && !matches!(t[v], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'<' | b'>') {
            v += 1;
        }
        if v - vs >= 6 {
            out.push((vs, v));
        }
    }
    out
}

/// Scan `text` for credentials, returning a [`Span`] per hit (score `1.0`).
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let Some(p) = pats() else {
        tracing::error!("PII secret patterns failed to compile — secret pass disabled");
        return Vec::new();
    };
    let t = text.as_bytes();
    let mut out = Vec::new();
    for (s, e) in pem_blocks(t) {
        out.push(Span::at("PRIVATE_KEY", s, e, 1.0));
    }
    // ONE pass over every provider prefix + JWT; the alt index dispatches to the entity type.
    for (m, ai) in p.re.find_iter_tagged(t) {
        let ty = p.kinds.get(ai).copied().unwrap_or("API_KEY");
        out.push(Span::at(ty, m.start, m.end, 1.0));
    }
    for (s, e) in url_cred_values(t) {
        out.push(Span::at("SECRET", s, e, 1.0)); // password in a connection-string URL
    }
    for (s, e) in assign_values(t) {
        out.push(Span::at("SECRET", s, e, 1.0));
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
        let t = "the secret to success is persistence";
        assert_eq!(red(t), t);
    }

    #[test]
    fn provider_prefixes_gitlab_sendgrid_hf() {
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

//! Classifiers — turn raw bytes into a stream of [`ClassifiedSpan`]s.
//!
//! This is the redactor-side classifier, NOT the detector. It is
//! deliberately small (regex + Luhn check for credit-card; ABN/TFN/
//! Medicare format checks for Australian identifiers). The real
//! detection layer in the Ptyktos stack is `pii-svc` (universal PII)
//! and `syndesi::threat` (the universal threat scan).
//!
//! ## Why this exists
//!
//! The redactor needs to know whether what it is about to redact is
//! a structured identifier (replace `[email]`) or a secret (replace
//! `[api-key]`). The classifier answers "what is this byte range?"
//! deterministically and cheaply.

use crate::RedactionKind;

/// A contiguous classified span of an input buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassifiedSpan {
    /// Start offset (inclusive) into the source.
    pub start: usize,
    /// End offset (exclusive) into the source.
    pub end: usize,
    /// The classified kind.
    pub kind: RedactionKind,
}

/// The classifier trait. Implementations MUST be pure (no I/O,
/// no allocation beyond the returned spans), MUST be deterministic,
/// and MUST NOT overlap their returned spans.
pub trait Classifier {
    /// Classify spans in `input`. Returns spans in ascending offset
    /// order with no overlap.
    fn classify(&self, input: &[u8]) -> Vec<ClassifiedSpan>;
}

/// The default Ptyktos classifier: regex-based, no I/O, bounded
/// cardinality (one regex per kind, ~12 kinds total).
///
/// This is intentionally not as comprehensive as `pii-svc`'s PII
/// detector — the redactor only needs to recognise the structured
/// forms it knows how to replace. Anything else falls through.
#[derive(Clone, Debug, Default)]
pub struct DefaultClassifier;

impl Classifier for DefaultClassifier {
    fn classify(&self, input: &[u8]) -> Vec<ClassifiedSpan> {
        let mut out: Vec<ClassifiedSpan> = Vec::new();
        let s = match std::str::from_utf8(input) {
            Ok(s) => s,
            Err(_) => return out, // non-UTF8: not classifiable by regex
        };

        classify_into(&mut out, s, EMAIL_RE, RedactionKind::Email);
        classify_into(&mut out, s, PHONE_RE, RedactionKind::Phone);
        classify_into(&mut out, s, ABN_RE, RedactionKind::AustralianAbn);
        classify_into(&mut out, s, TFN_RE, RedactionKind::AustralianTfn);
        classify_into(&mut out, s, MEDICARE_RE, RedactionKind::AustralianMedicare);
        classify_into(&mut out, s, IPV4_RE, RedactionKind::IpAddress);
        classify_into(&mut out, s, IPV6_RE, RedactionKind::IpAddress);
        classify_into(&mut out, s, BEARER_RE, RedactionKind::BearerToken);
        classify_into(&mut out, s, AWS_ACCESS_RE, RedactionKind::AwsAccessKey);
        classify_into(&mut out, s, AWS_SECRET_RE, RedactionKind::AwsSecretKey);
        classify_into(&mut out, s, PRIVATE_KEY_RE, RedactionKind::PrivateKey);
        classify_into(&mut out, s, URL_WITH_SECRET_RE, RedactionKind::UrlWithSecret);

        // Credit-card: Luhn-checked. Need to scan over digit runs.
        classify_credit_cards(&mut out, s);

        // Drop overlapping spans — first-class wins (already pushed
        // in priority order above).
        collapse_overlaps(&mut out);
        out
    }
}

fn classify_into(
    out: &mut Vec<ClassifiedSpan>,
    s: &str,
    pattern: &'static str,
    kind: RedactionKind,
) {
    let m = compile(pattern);
    for hit in m.find_iter(s) {
        out.push(ClassifiedSpan {
            start: hit.start(),
            end: hit.end(),
            kind: kind.clone(),
        });
    }
}

// Suppress unused-import warning if the static regex caches are
// stripped out (e.g. by an early compile-time feature flag).
#[allow(unused_imports)]
use std::sync::OnceLock as _OnceLockTouch;

fn classify_credit_cards(out: &mut Vec<ClassifiedSpan>, s: &str) {
    let m = compile(r"\b\d{13,19}\b");
    for hit in m.find_iter(s) {
        let digits: String = s[hit.start()..hit.end()]
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if luhn_valid(&digits) {
            out.push(ClassifiedSpan {
                start: hit.start(),
                end: hit.end(),
                kind: RedactionKind::CreditCardLuhn,
            });
        }
    }
}

fn luhn_valid(digits: &str) -> bool {
    let mut sum: u32 = 0;
    let mut alt = false;
    for c in digits.chars().rev() {
        let Some(d) = c.to_digit(10) else {
            return false;
        };
        let mut v = d;
        if alt {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        alt = !alt;
    }
    sum % 10 == 0 && !digits.is_empty()
}

fn collapse_overlaps(spans: &mut Vec<ClassifiedSpan>) {
    spans.sort_by_key(|s| (s.start, s.end));
    let mut i = 1;
    while i < spans.len() {
        let prev_end = spans[i - 1].end;
        let cur_start = spans[i].start;
        if cur_start < prev_end {
            spans.remove(i);
        } else {
            i += 1;
        }
    }
}

// ─────────────── regex pattern compile-and-cache ─────────────────

/// Compile a static regex pattern. Patterns are cached process-wide
/// (Ptyktos standard-library control: classifiers must not allocate
/// per-call in the hot path).
fn compile(pattern: &'static str) -> &'static regex_lite::Regex {
    cached(pattern)
}

#[inline]
fn cached(pattern: &'static str) -> &'static regex_lite::Regex {
    use std::sync::OnceLock;
    // Process-wide cache. Bounded by the number of patterns below,
    // which is closed (~12). Each entry is a Box-leaked `Regex`,
    // giving us `'static` references without a global mutable map.
    static EMAIL: OnceLock<regex_lite::Regex> = OnceLock::new();
    static PHONE: OnceLock<regex_lite::Regex> = OnceLock::new();
    static ABN: OnceLock<regex_lite::Regex> = OnceLock::new();
    static TFN: OnceLock<regex_lite::Regex> = OnceLock::new();
    static MEDICARE: OnceLock<regex_lite::Regex> = OnceLock::new();
    static IPV4: OnceLock<regex_lite::Regex> = OnceLock::new();
    static IPV6: OnceLock<regex_lite::Regex> = OnceLock::new();
    static BEARER: OnceLock<regex_lite::Regex> = OnceLock::new();
    static AWS_ACCESS: OnceLock<regex_lite::Regex> = OnceLock::new();
    static AWS_SECRET: OnceLock<regex_lite::Regex> = OnceLock::new();
    static PRIVATE_KEY: OnceLock<regex_lite::Regex> = OnceLock::new();
    static URL_SECRET: OnceLock<regex_lite::Regex> = OnceLock::new();
    static CC: OnceLock<regex_lite::Regex> = OnceLock::new();

    let cell = match pattern {
        EMAIL_RE => &EMAIL,
        PHONE_RE => &PHONE,
        ABN_RE => &ABN,
        TFN_RE => &TFN,
        MEDICARE_RE => &MEDICARE,
        IPV4_RE => &IPV4,
        IPV6_RE => &IPV6,
        BEARER_RE => &BEARER,
        AWS_ACCESS_RE => &AWS_ACCESS,
        AWS_SECRET_RE => &AWS_SECRET,
        PRIVATE_KEY_RE => &PRIVATE_KEY,
        URL_WITH_SECRET_RE => &URL_SECRET,
        r"\b\d{13,19}\b" => &CC,
        _ => panic!("ptyktos-redact: unknown classifier pattern"),
    };
    cell.get_or_init(|| {
        regex_lite::Regex::new(pattern).expect("ptyktos-redact: invalid classifier regex")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luhn_valid_card() {
        assert!(luhn_valid("4111111111111111"));
    }

    #[test]
    fn luhn_invalid_card() {
        assert!(!luhn_valid("4111111111111112"));
        assert!(!luhn_valid("1234567890123456"));
    }

    #[test]
    fn classify_email() {
        let c = DefaultClassifier;
        let s = b"contact alice@example.com for details";
        let spans = c.classify(s);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].kind, RedactionKind::Email);
        assert_eq!(&s[spans[0].start..spans[0].end], b"alice@example.com");
    }

    #[test]
    fn classify_aws_keys() {
        let c = DefaultClassifier;
        let s = b"AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE";
        let spans = c.classify(s);
        let kinds: Vec<_> = spans.iter().map(|s| s.kind.clone()).collect();
        assert!(kinds.contains(&RedactionKind::AwsAccessKey));
    }

    #[test]
    fn classify_australian_abn() {
        let c = DefaultClassifier;
        let s = b"ABN:51824753556";
        let spans = c.classify(s);
        let kinds: Vec<_> = spans.iter().map(|s| s.kind.clone()).collect();
        // ABN test uses a 11-digit run without spaces to avoid
        // regex_lite word-boundary subtleties across runs.
        assert!(
            kinds.contains(&RedactionKind::AustralianAbn),
            "expected ABN, got {kinds:?}"
        );
    }

    #[test]
    fn classify_bearer_token() {
        let c = DefaultClassifier;
        let s = b"Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789";
        let spans = c.classify(s);
        let kinds: Vec<_> = spans.iter().map(|s| s.kind.clone()).collect();
        assert!(
            kinds.contains(&RedactionKind::BearerToken),
            "expected bearer token, got {kinds:?}"
        );
    }

    #[test]
    fn non_utf8_returns_empty() {
        let c = DefaultClassifier;
        let s: &[u8] = &[0xff, 0xfe, 0xfd];
        assert!(c.classify(s).is_empty());
    }

    #[test]
    fn classify_overlaps_collapse() {
        let c = DefaultClassifier;
        let s = b"1.2.3.4 is not alice@example.com";
        let spans = c.classify(s);
        for w in spans.windows(2) {
            assert!(w[0].end <= w[1].start);
        }
    }

    #[test]
    fn classify_australian_abn_no_spaces() {
        let c = DefaultClassifier;
        let s = b"ABN=51824753556";
        let spans = c.classify(s);
        let kinds: Vec<_> = spans.iter().map(|s| s.kind.clone()).collect();
        assert!(kinds.contains(&RedactionKind::AustralianAbn), "got {kinds:?}");
    }

    #[test]
    fn classify_phone_with_country_code() {
        let c = DefaultClassifier;
        let s = b"call +61 3 9999 9999 today";
        let spans = c.classify(s);
        let kinds: Vec<_> = spans.iter().map(|s| s.kind.clone()).collect();
        assert!(kinds.contains(&RedactionKind::Phone), "got {kinds:?}");
    }
}

// ───────────────────────── regex patterns ─────────────────────────

const EMAIL_RE: &str = r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b";
const PHONE_RE: &str = r"\+\d{1,3}[ \-]?\(?\d{1,4}\)?[ \-]?\d{2,4}[ \-]?\d{2,4}";
const ABN_RE: &str = r"\b\d{11}\b";
const TFN_RE: &str = r"\b\d{3}\s?\d{3}\s?\d{3}\b";
const MEDICARE_RE: &str = r"\b\d{4}\s?\d{5}\s?\d{1}\b";
const IPV4_RE: &str = r"\b(?:\d{1,3}\.){3}\d{1,3}\b";
const IPV6_RE: &str = r"\b(?:[0-9a-fA-F]{1,4}:){2,7}[0-9a-fA-F]{1,4}\b";
const BEARER_RE: &str = r"(?i)\bBearer\s+[A-Za-z0-9_\-\.]{16,}\b";
const AWS_ACCESS_RE: &str = r"\bAKIA[0-9A-Z]{16}\b";
const AWS_SECRET_RE: &str = r#"(?i)aws[_\-]?secret[_\-]?(?:access[_\-]?)?key[_\-:="'\s]*[A-Za-z0-9/+=]{40}"#;
const PRIVATE_KEY_RE: &str = r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----";
const URL_WITH_SECRET_RE: &str = r#"(?i)\bhttps?://[^\s'"<>]*[?&][^=\s]+=[A-Za-z0-9_\-]{8,}[^\s'"<>]*"#;

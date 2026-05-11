//! Pass 1 — deterministic regex + checksum. Ported from `pademelon-pii-worker`'s `regex_pass`,
//! with the patterns hoisted into `OnceLock`s (this is a long-lived server, not a Worker).
//!
//! Detects: `EMAIL_ADDRESS`, `IP_ADDRESS` (IPv4, score `0.9`), `PHONE_NUMBER` (AU formats),
//! `CREDIT_CARD` (Luhn-validated), `AU_TFN` (9 digits, weighted mod-11), `AU_ABN` (11 digits,
//! subtract 1 from d0 then weighted mod-89), `AU_MEDICARE` (10–11 digits, weighted mod-10 on
//! the first 8 vs d8). All score `1.0` except IPs.

use std::sync::OnceLock;

use regex::Regex;

use crate::merge::Span;

struct Patterns {
    email: Regex,
    ipv4: Regex,
    phone: Regex,
    card: Regex,
    digits: Regex,
}

fn patterns() -> Option<&'static Patterns> {
    static P: OnceLock<Option<Patterns>> = OnceLock::new();
    P.get_or_init(|| {
        Some(Patterns {
            email: Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b").ok()?,
            ipv4: Regex::new(
                r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b",
            )
            .ok()?,
            // AU phone: +61 / 0 prefix, area/mobile digit, 8 more digits, spaces/dashes/() tolerated.
            phone: Regex::new(r"(?:\+?61[\s\-]?|0)\(?[2-578]\)?(?:[\s\-]?\d){8}\b").ok()?,
            // Candidate 13–19-digit runs (spaces/dashes) -> Luhn-checked below.
            card: Regex::new(r"\b(?:\d[ \-]?){12,18}\d\b").ok()?,
            // Bare digit runs of plausible AU-id length -> checksum-checked below.
            digits: Regex::new(r"\b\d{8,11}\b").ok()?,
        })
    })
    .as_ref()
}

/// Scan `text`, returning every regex/checksum hit as a [`Span`].
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let Some(p) = patterns() else {
        tracing::error!("PII regex patterns failed to compile — regex pass disabled");
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in p.email.find_iter(text) {
        out.push(Span::at("EMAIL_ADDRESS", m.start(), m.end(), 1.0));
    }
    for m in p.ipv4.find_iter(text) {
        out.push(Span::at("IP_ADDRESS", m.start(), m.end(), 0.9));
    }
    for m in p.phone.find_iter(text) {
        out.push(Span::at("PHONE_NUMBER", m.start(), m.end(), 0.9));
    }
    for m in p.card.find_iter(text) {
        let raw: String = m.as_str().chars().filter(char::is_ascii_digit).collect();
        if (13..=19).contains(&raw.len()) && luhn_ok(&raw) {
            out.push(Span::at("CREDIT_CARD", m.start(), m.end(), 1.0));
        }
    }
    for m in p.digits.find_iter(text) {
        let d = m.as_str();
        let ty = if d.len() == 9 && tfn_ok(d) {
            Some("AU_TFN")
        } else if d.len() == 11 && abn_ok(d) {
            Some("AU_ABN")
        } else if (10..=11).contains(&d.len()) && medicare_ok(d) {
            Some("AU_MEDICARE")
        } else {
            None
        };
        if let Some(entity_type) = ty {
            out.push(Span::at(entity_type, m.start(), m.end(), 1.0));
        }
    }
    out
}

fn to_digits(s: &str) -> Vec<u32> {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| u32::from(b - b'0'))
        .collect()
}

/// Luhn (mod-10) checksum.
#[must_use]
pub fn luhn_ok(s: &str) -> bool {
    let d = to_digits(s);
    if d.is_empty() {
        return false;
    }
    let mut sum = 0u32;
    for (i, &v) in d.iter().rev().enumerate() {
        let mut v = v;
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

/// 9-digit Australian Tax File Number — weighted mod-11 (weights 1,4,3,7,5,8,6,9,10).
#[must_use]
pub fn tfn_ok(s: &str) -> bool {
    const W: [u32; 9] = [1, 4, 3, 7, 5, 8, 6, 9, 10];
    let d = to_digits(s);
    if d.len() != 9 {
        return false;
    }
    let sum: u32 = d.iter().zip(W).map(|(v, w)| v * w).sum();
    sum % 11 == 0
}

/// 11-digit Australian Business Number — subtract 1 from the first digit, weighted mod-89
/// (weights 10,1,3,5,7,9,11,13,15,17,19).
#[must_use]
pub fn abn_ok(s: &str) -> bool {
    const W: [u32; 11] = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
    let mut d = to_digits(s);
    if d.len() != 11 {
        return false;
    }
    d[0] = d[0].wrapping_sub(1);
    let sum: u32 = d.iter().zip(W).map(|(v, w)| v.wrapping_mul(w)).sum();
    sum % 89 == 0
}

/// 10–11-digit Medicare card — 8 base digits; the 9th is the check digit
/// (weights 1,3,7,9,1,3,7,9 on d[..8], sum % 10 == d[8]).
#[must_use]
pub fn medicare_ok(s: &str) -> bool {
    const W: [u32; 8] = [1, 3, 7, 9, 1, 3, 7, 9];
    let d = to_digits(s);
    if d.len() < 10 {
        return false;
    }
    let sum: u32 = d[..8].iter().zip(W).map(|(v, w)| v * w).sum();
    sum % 10 == d[8]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::{apply, merge_spans};

    #[test]
    fn detects_email_and_ip() {
        let text = "mail jane.doe@example.com from 203.0.113.7 ok";
        let spans = scan(text);
        let kinds: Vec<&str> = spans.iter().map(|s| s.entity_type.as_ref()).collect();
        assert!(kinds.contains(&"EMAIL_ADDRESS"));
        assert!(kinds.contains(&"IP_ADDRESS"));
        let merged = merge_spans(spans, text.len());
        let red = apply(text, &merged);
        assert!(red.contains("[EMAIL_ADDRESS]"));
        assert!(red.contains("[IP_ADDRESS]"));
    }

    #[test]
    fn luhn_validates_known_test_card() {
        // Visa test number — valid Luhn.
        assert!(luhn_ok("4111111111111111"));
        assert!(!luhn_ok("4111111111111112"));
    }

    #[test]
    fn tfn_checksum() {
        // 123456782 satisfies the weighted mod-11 (sum = 99).
        assert!(tfn_ok("123456782"));
        assert!(!tfn_ok("123456789"));
    }

    #[test]
    fn abn_checksum() {
        // 51824753556 — the canonical ABN example from the ATO algorithm docs.
        assert!(abn_ok("51824753556"));
        assert!(!abn_ok("51824753557"));
    }

    #[test]
    fn medicare_checksum() {
        // 2123456701 — base digits 21234567, weighted sum 170, 170 % 10 == 0 == d[8]; d[9]=1 is the
        // issue number (not part of the checksum). Flipping the check digit breaks it.
        assert!(medicare_ok("2123456701"));
        assert!(!medicare_ok("2123456711"));
    }

    #[test]
    fn phone_detected() {
        let text = "call 0412 345 678 or +61 3 9123 4567";
        let n = scan(text)
            .iter()
            .filter(|s| s.entity_type == "PHONE_NUMBER")
            .count();
        assert!(n >= 1);
    }
}

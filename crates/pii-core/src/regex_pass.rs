//! Pass 1 — deterministic regex + checksum. Ported from `pademelon-pii-worker`'s `regex_pass`.
//!
//! Detects: `EMAIL_ADDRESS`, `IP_ADDRESS` (IPv4 + IPv6, score `0.9`), `PHONE_NUMBER` (AU / US /
//! E.164), `CREDIT_CARD` (Luhn-validated), `AU_TFN` (9 digits, weighted mod-11), `AU_ABN` (11
//! digits, subtract 1 from d0 then weighted mod-89), `AU_MEDICARE` (10–11 digits, weighted mod-10
//! on the first 8 vs d8). AU IDs are matched both contiguous and in their canonical spaced/
//! hyphenated groupings. All score `1.0` except IPs.
//!
//! Zero-dependency: email is a `tmatch` pattern (the in-tree regex-syntax engine); IPv4/IPv6/phone/
//! card/AU-ID are nested-group shapes, so they're direct candidate-finders feeding the checksums —
//! the framework move: collapse the regex to the structural check it stands for.

#![allow(clippy::many_single_char_names)]

use std::sync::OnceLock;

use crate::merge::Span;
use crate::tmatch::Regex;

fn email_re() -> Option<&'static Regex> {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b").ok())
        .as_ref()
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// maximal word-bounded runs of `[0-9 \-]`, trimmed to digit boundaries (the card / AU-ID finder).
fn digit_runs(t: &[u8]) -> Vec<(usize, usize)> {
    let sep = |b: u8| b == b' ' || b == b'-';
    let n = t.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !(t[i].is_ascii_digit() || sep(t[i])) {
            i += 1;
            continue;
        }
        let rs = i;
        while i < n && (t[i].is_ascii_digit() || sep(t[i])) {
            i += 1;
        }
        let Some(s) = (rs..i).find(|&j| t[j].is_ascii_digit()) else {
            continue;
        };
        let e = (rs..i).rev().find(|&j| t[j].is_ascii_digit()).unwrap_or(s) + 1;
        if (s == 0 || !is_word(t[s - 1])) && (e == n || !is_word(t[e])) {
            out.push((s, e));
        }
    }
    out
}

/// dotted-quad IPv4 (each octet 0–255), word-bounded.
fn ipv4_spans(t: &[u8]) -> Vec<(usize, usize)> {
    let n = t.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if t[i].is_ascii_digit() && (i == 0 || !is_word(t[i - 1])) {
            if let Some(e) = parse_ipv4(t, i) {
                if e == n || !is_word(t[e]) {
                    out.push((i, e));
                    i = e;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn parse_ipv4(t: &[u8], mut i: usize) -> Option<usize> {
    let n = t.len();
    for k in 0..4 {
        let s = i;
        while i < n && t[i].is_ascii_digit() && i - s < 3 {
            i += 1;
        }
        if i == s {
            return None;
        }
        let v: u32 = std::str::from_utf8(&t[s..i]).ok()?.parse().ok()?;
        if v > 255 {
            return None;
        }
        if k < 3 {
            if i < n && t[i] == b'.' {
                i += 1;
            } else {
                return None;
            }
        }
    }
    Some(i)
}

/// maximal `[0-9A-Fa-f:]` runs that parse as an IPv6 address.
fn ipv6_spans(t: &[u8]) -> Vec<(usize, usize)> {
    let hexc = |b: u8| b.is_ascii_hexdigit() || b == b':';
    let n = t.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !hexc(t[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < n && hexc(t[i]) {
            i += 1;
        }
        let run = &t[s..i];
        if run.contains(&b':') && run.iter().any(u8::is_ascii_hexdigit) {
            if let Ok(ss) = std::str::from_utf8(run) {
                if ss.parse::<std::net::Ipv6Addr>().is_ok() {
                    out.push((s, i));
                }
            }
        }
    }
    out
}

/// phone numbers: runs of `[0-9 ().+-]`; a leading `+` ⇒ E.164 (8–15 digits), otherwise a
/// 10–11-digit run *with* a separator (AU national / US NANP). Word-bounded; digits only is dropped.
fn phone_spans(t: &[u8]) -> Vec<(usize, usize)> {
    let sep = |b: u8| matches!(b, b' ' | b'(' | b')' | b'-' | b'.' | b'+');
    let n = t.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !(t[i].is_ascii_digit() || sep(t[i])) {
            i += 1;
            continue;
        }
        let rs = i;
        while i < n && (t[i].is_ascii_digit() || sep(t[i])) {
            i += 1;
        }
        let Some(fd) = (rs..i).find(|&j| t[j].is_ascii_digit()) else {
            continue;
        };
        let ld = (rs..i).rev().find(|&j| t[j].is_ascii_digit()).unwrap_or(fd);
        let s = if fd > rs && t[fd - 1] == b'+' { fd - 1 } else { fd };
        let e = ld + 1;
        if (s > 0 && is_word(t[s - 1])) || (e < n && is_word(t[e])) {
            continue;
        }
        let nd = t[s..e].iter().filter(|b| b.is_ascii_digit()).count();
        let has_sep = t[s..e].iter().any(|&b| matches!(b, b' ' | b'(' | b')' | b'-' | b'.'));
        let plus = t[s] == b'+';
        if (plus && (8..=15).contains(&nd)) || (!plus && (10..=11).contains(&nd) && has_sep) {
            out.push((s, e));
        }
    }
    out
}

/// Scan `text`, returning every regex/checksum hit as a [`Span`].
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let t = text.as_bytes();
    let mut out = Vec::new();
    if let Some(re) = email_re() {
        for m in re.find_iter(t) {
            out.push(Span::at("EMAIL_ADDRESS", m.start, m.end, 1.0));
        }
    }
    for (s, e) in ipv4_spans(t) {
        out.push(Span::at("IP_ADDRESS", s, e, 0.9));
    }
    for (s, e) in ipv6_spans(t) {
        out.push(Span::at("IP_ADDRESS", s, e, 0.9));
    }
    for (s, e) in phone_spans(t) {
        out.push(Span::at("PHONE_NUMBER", s, e, 0.9));
    }
    // card + AU IDs share the digit-run finder; dispatch on digit count after stripping separators.
    for (s, e) in digit_runs(t) {
        let d = std::str::from_utf8(&t[s..e]).unwrap_or("");
        let nd = t[s..e].iter().filter(|b| b.is_ascii_digit()).count();
        if (13..=19).contains(&nd) {
            let raw: String = d.chars().filter(char::is_ascii_digit).collect();
            if luhn_ok(&raw) {
                out.push(Span::at("CREDIT_CARD", s, e, 1.0));
            }
        } else if nd == 9 && tfn_ok(d) {
            out.push(Span::at("AU_TFN", s, e, 1.0));
        } else if nd == 11 && abn_ok(d) {
            out.push(Span::at("AU_ABN", s, e, 1.0));
        } else if (10..=11).contains(&nd) && medicare_ok(d) {
            out.push(Span::at("AU_MEDICARE", s, e, 1.0));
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
        assert!(luhn_ok("4111111111111111"));
        assert!(!luhn_ok("4111111111111112"));
    }

    #[test]
    fn tfn_checksum() {
        assert!(tfn_ok("123456782"));
        assert!(!tfn_ok("123456789"));
    }

    #[test]
    fn abn_checksum() {
        assert!(abn_ok("51824753556"));
        assert!(!abn_ok("51824753557"));
    }

    #[test]
    fn medicare_checksum() {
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

    #[test]
    fn spaced_and_hyphenated_au_ids() {
        let spans = scan("TFN 123 456 782, ABN 51 824 753 556, alt 123-456-782");
        let kinds: Vec<&str> = spans.iter().map(|s| s.entity_type.as_ref()).collect();
        assert!(kinds.contains(&"AU_TFN"), "got {kinds:?}");
        assert!(kinds.contains(&"AU_ABN"), "got {kinds:?}");
        assert_eq!(
            kinds.iter().filter(|k| **k == "AU_TFN").count(),
            2,
            "got {kinds:?}"
        );
    }

    #[test]
    fn us_and_intl_phone() {
        let spans = scan("call 415-555-1212 or (212) 867-5309 or +44 20 7946 0958");
        let n = spans
            .iter()
            .filter(|s| s.entity_type == "PHONE_NUMBER")
            .count();
        assert!(n >= 3, "got {n}");
    }

    #[test]
    fn ipv6_detected() {
        let spans = scan("from 2001:db8::1 and fe80::1 ok");
        let kinds: Vec<&str> = spans.iter().map(|s| s.entity_type.as_ref()).collect();
        assert!(
            kinds.iter().filter(|k| **k == "IP_ADDRESS").count() >= 2,
            "got {kinds:?}"
        );
    }
}

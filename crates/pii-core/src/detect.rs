//! The deterministic detection sweep — **one web pass over the stream** (`Substrate/Algebra/Web.lean`).
//!
//! The former three passes (`regex_pass`, `secrets`, `intl`) each walked the whole text; that is the
//! re-scan drag Axiom V forbids. Here every recognizer rides ONE sweep: at each byte (a web node) a
//! single `active[byte]` GET (the NB/Set membership face) skips the prose, and a first-byte dispatch
//! (the B/Map face on a dense `[_;256]` carrier — `HashTrinity.lean`'s carrier note) routes to the
//! recognizers that could *start* there. The prose — the rest — is touched once, not three-plus
//! times; that is how it beats a per-pattern DFA without SIMD (the DFA still transitions on every
//! prose byte; the sweep reads one array entry and moves on).
//!
//! Three recognizer families share the walk:
//!   * **combined pattern** — email, provider keys, JWT, the separator/letter international IDs, the
//!     canonical AU-ID groupings, US/E.164 phones — one [`tmatch::Regex`] alternation, dispatched by
//!     the engine's per-position [`Regex::matches_at`] and the alternative index (the tagged GET).
//!   * **bare-digit `by_len`** — every pure `\d{N}` identifier (AU TFN/ABN/Medicare + the bare
//!     international IDs) read off ONE digit run and dispatched by its length (the dense-array GET).
//!   * **byte validators** — IPv4, IPv6, credit card, AU phone, PEM blocks, `scheme://user:PASS@`,
//!     and `keyword=VALUE` — the shapes a finite-automaton expresses awkwardly, collapsed to the
//!     structural check they stand for, parsed in-place at their trigger byte.
//!
//! Format-anchored by construction: a recognizer matches its *real* shape (the SSN `3-2-4`, the TFN
//! `3-3-3` or bare run, the canonical phone groupings), never an any-separator digit blob — so the
//! merge resolves genuine overlaps instead of an `else if` chain guessing one label. The pure
//! checksums live in their domain modules ([`crate::intl`], [`crate::regex_pass`]); this file is the
//! one structure (the sweep), they are the per-domain `/`.

// the byte validators index a stream with the conventional `i/j/k` cursors and `s/e` span bounds.
#![allow(clippy::many_single_char_names)]

use std::net::Ipv6Addr;
use std::sync::OnceLock;

use crate::hash::{first_merge, insert_with_ord, OMap};
use crate::intl::{
    aadhaar_ok, ae_eid_ok, bsn_ok, cn_ric_ok, codice_fiscale_ok, de_idnr_ok, dni_ok, id_nik_ok,
    il_id_ok, iban_ok, jp_corp_ok, jp_mynumber_ok, my_nric_ok, nhs_ok, nie_ok, nip_ok, nir_ok,
    nz_ird_ok, pan_ok, pesel_ok, rrn_ok, sa_id_ok, sg_nric_ok, ssn_ok, th_nid_ok, tr_tckn_ok,
    tw_nid_ok, vn_cccd_ok,
};
use crate::merge::Span;
use crate::regex_pass::{abn_ok, luhn_ok, medicare_ok, tfn_ok};
use crate::tmatch::{Dfa, Regex};

const CONTEXT_WINDOW: usize = 40;

fn always(_: &str) -> bool {
    true
}

/// E.164: a leading `+` then 8–15 digits (separators tolerated) — the digit-count check the
/// permissive `\+\d[\d .()\-]{6,18}\d` candidate stands for.
fn phone_intl_ok(s: &str) -> bool {
    let nd = s.bytes().filter(u8::is_ascii_digit).count();
    (8..=15).contains(&nd)
}

// ── the combined-pattern family ────────────────────────────────────────────

/// What an alternative of the combined pattern emits when it matches+validates.
#[derive(Clone, Copy)]
enum Action {
    /// a single entity type, gated by a validator (+ optional keyword context).
    Typed {
        ty: &'static str,
        validate: fn(&str) -> bool,
        score: f32,
        ctx: Option<u16>,
        order: u16,
    },
    /// the canonical AU-ID groupings: strip separators, dispatch by digit count (the OLD `else if`).
    AuGroup { order: u16 },
    /// a bare `\d{6,18}` run: dispatch by length through `by_len` (every AU + international ID that
    /// is a plain digit run). The DFA recognizes the run; this fans it out by `end - start`.
    DigitFamily,
}

/// One row of the combined-pattern table: a `tmatch` pattern (possibly several top-level `|`
/// alternatives) and the action every one of its alternatives takes.
struct PatRow {
    pattern: &'static str,
    action: Action,
}

/// A bare-digit recognizer: read off one `\b\d{len}\b` run, dispatched by length (`by_len[len]`).
struct DigitRec {
    ty: &'static str,
    leading: fn(u8) -> bool,
    validate: fn(&str) -> bool,
    score: f32,
    ctx: Option<u16>,
    order: u16,
}

fn lead_any(_: u8) -> bool {
    true
}
fn lead_12(b: u8) -> bool {
    b == b'1' || b == b'2'
}
fn lead_1to9(b: u8) -> bool {
    (b'1'..=b'9').contains(&b)
}

/// The assembled registry: one combined regex + its per-alternative actions, the bare-digit
/// `by_len` carrier, the compiled context keyword matchers, and the `active[256]` union prefilter.
struct Registry {
    dfa: Dfa,
    alt_action: Vec<Action>,
    by_len: Vec<Vec<DigitRec>>,
    contexts: Vec<Regex>,
    active: [bool; 256],
}

/// Provider credential prefixes — shape-only, all ⇒ `API_KEY`. No internal `|`, so each is one alt.
const API_PATTERNS: &[&str] = &[
    r"sk-ant-[A-Za-z0-9\-]{20,}",
    r"\bsk-[A-Za-z0-9_\-]{20,}",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",
    r"\bgh[posru]_[A-Za-z0-9]{20,}\b",
    r"\bglpat-[A-Za-z0-9_\-]{20,}",
    r"\bAKIA[A-Z0-9]{16}\b",
    r"\bASIA[A-Z0-9]{16}\b",
    r"\bAIza[0-9A-Za-z\-_]{20,}\b",
    r"\bya29\.[0-9A-Za-z\-_]{20,}",
    r"\bxox[baprse]-[A-Za-z0-9\-]{10,}",
    r"https://hooks\.slack\.com/services/[A-Za-z0-9/]{20,}",
    r"\brk_live_[A-Za-z0-9]{20,}\b",
    r"\bsk_live_[A-Za-z0-9]{20,}\b",
    r"\bpk_live_[A-Za-z0-9]{20,}\b",
    r"\brk_test_[A-Za-z0-9]{20,}\b",
    r"\bsk_test_[A-Za-z0-9]{20,}\b",
    r"\bpk_test_[A-Za-z0-9]{20,}\b",
    r"\bshpat_[a-fA-F0-9]{32}\b",
    r"\bshpss_[a-fA-F0-9]{32}\b",
    r"\bshpca_[a-fA-F0-9]{32}\b",
    r"\bshppa_[a-fA-F0-9]{32}\b",
    r"\bSG\.[A-Za-z0-9_\-]{22}\.[A-Za-z0-9_\-]{43}\b",
    r"\bSK[a-f0-9]{32}\b",
    r"\bkey-[a-f0-9]{32}\b",
    r"\b[a-f0-9]{32}-us[0-9]{1,2}\b",
    r"\bdop_v1_[a-f0-9]{64}\b",
    r"\bhf_[A-Za-z0-9]{30,}\b",
    r"\bnpm_[A-Za-z0-9]{36}\b",
    r"\bpypi-AgEI[A-Za-z0-9_\-]{50,}",
    r"\bdckr_pat_[A-Za-z0-9_\-]{20,}",
    r"\b\d{8,10}:[A-Za-z0-9_\-]{35}\b",
    r"https://discord\.com/api/webhooks/[0-9]+/[A-Za-z0-9_\-]+",
    r"https://discordapp\.com/api/webhooks/[0-9]+/[A-Za-z0-9_\-]+",
];

const JWT_PATTERN: &str =
    r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b";

/// Compile a lowercased keyword matcher into `contexts`, returning its index (the context table is
/// small and sparse). Resolved at the call site so the digit and pattern builders never share a
/// mutable borrow of `contexts`.
fn add_ctx(contexts: &mut Vec<Regex>, kw: &str) -> Option<u16> {
    let re = Regex::new(kw).ok()?;
    contexts.push(re);
    u16::try_from(contexts.len() - 1).ok()
}

#[allow(clippy::too_many_lines)] // one flat registry table reads better as a single list
fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        let mut contexts: Vec<Regex> = Vec::new();

        // ── the bare-digit family (AU + international), dispatched by run length ──
        let mut by_len: Vec<Vec<DigitRec>> = (0..19).map(|_| Vec::new()).collect();
        let mut dr = |ty,
                      len: usize,
                      leading: fn(u8) -> bool,
                      validate: fn(&str) -> bool,
                      score,
                      ctx: Option<u16>,
                      order: u16| {
            by_len[len].push(DigitRec {
                ty,
                leading,
                validate,
                score,
                ctx,
                order,
            });
        };
        // AU bare runs (the `\d{8,11}` half of OLD's `au_id`).
        dr("AU_TFN", 9, lead_any, tfn_ok, 1.0, None, 100);
        dr("AU_ABN", 11, lead_any, abn_ok, 1.0, None, 101);
        dr("AU_MEDICARE", 10, lead_any, medicare_ok, 1.0, None, 102);
        dr("AU_MEDICARE", 11, lead_any, medicare_ok, 1.0, None, 102);
        // international bare-digit IDs.
        dr("FR_NIR", 15, lead_12, nir_ok, 1.0, None, 5);
        dr("PL_PESEL", 11, lead_any, pesel_ok, 0.9, add_ctx(&mut contexts, r"\bpesel\b"), 6);
        dr("NL_BSN", 9, lead_any, bsn_ok, 0.9, add_ctx(&mut contexts, r"\bbsn\b"), 8);
        dr("DE_STEUER_ID", 11, lead_any, de_idnr_ok, 0.9,
            add_ctx(&mut contexts, r"\bsteuer\b|\bidnr\b"), 9);
        dr("JP_MYNUMBER", 12, lead_any, jp_mynumber_ok, 0.9,
            add_ctx(&mut contexts, r"\bmy[ -]?number\b|\bindividual number\b"), 17);
        dr("JP_CORP", 13, lead_any, jp_corp_ok, 0.9,
            add_ctx(&mut contexts, r"\bcorporate number\b|\bhoujin\b|\bhojin\b"), 18);
        dr("TR_TCKN", 11, lead_1to9, tr_tckn_ok, 0.9,
            add_ctx(&mut contexts, r"\btckn\b|\bkimlik\b|\bt\.?c\.?\b"), 19);
        dr("IL_ID", 9, lead_any, il_id_ok, 0.85,
            add_ctx(&mut contexts, r"\bteudat\b|\bzehut\b|\bisraeli?\b"), 23);
        dr("SA_ID", 10, lead_12, sa_id_ok, 0.85,
            add_ctx(&mut contexts, r"\biqama\b|\bsaudi\b|\bnational id\b"), 25);
        dr("ID_NIK", 16, lead_any, id_nik_ok, 0.7, add_ctx(&mut contexts, r"\bnik\b|\bktp\b"), 26);
        dr("VN_CCCD", 12, lead_any, vn_cccd_ok, 0.6,
            add_ctx(&mut contexts, r"\bcccd\b|\bcmnd\b|\bcan cuoc\b"), 28);

        // ── the combined-pattern rows (separators / letters / literals) ──
        let typed = |ty, validate: fn(&str) -> bool, score, ctx: Option<u16>, order| Action::Typed {
            ty,
            validate,
            score,
            ctx,
            order,
        };
        let mut rows: Vec<PatRow> = Vec::new();
        let mut push = |pattern, action| rows.push(PatRow { pattern, action });

        push(
            r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
            typed("EMAIL_ADDRESS", always, 1.0, None, 200),
        );
        // provider keys + JWT (literal-led; one membership GET serves all 33+1).
        for p in API_PATTERNS {
            push(p, typed("API_KEY", always, 1.0, None, 210));
        }
        push(JWT_PATTERN, typed("JWT", always, 1.0, None, 211));
        // phones expressible as class/quantifier patterns (US NANP, E.164); AU is a byte parser.
        push(
            r"\b\+?1[ .\-]?\(?[2-9]\d{2}\)?[ .\-]?[2-9]\d{2}[ .\-]?\d{4}\b",
            typed("PHONE_NUMBER", always, 0.9, None, 220),
        );
        push(
            r"\b\(?[2-9]\d{2}\)?[ .\-][2-9]\d{2}[ .\-]\d{4}\b",
            typed("PHONE_NUMBER", always, 0.9, None, 220),
        );
        push(
            r"\+\d[\d .()\-]{6,18}\d",
            typed("PHONE_NUMBER", phone_intl_ok, 0.9, None, 221),
        );
        // the separator / letter international IDs.
        push(r"\b\d{3}[ -]\d{2}[ -]\d{4}\b", typed("US_SSN", ssn_ok, 1.0, None, 0));
        push(r"\b[A-Z]{2}\d{2}[A-Z0-9 ]{10,42}\b", typed("IBAN", iban_ok, 1.0, None, 1));
        push(r"\b\d{3}[ -]?\d{3}[ -]?\d{4}\b", typed("UK_NHS", nhs_ok, 1.0, None, 2));
        push(r"\b\d{8}[A-Za-z]\b", typed("ES_DNI", dni_ok, 1.0, None, 3));
        push(r"\b[XYZxyz]\d{7}[A-Za-z]\b", typed("ES_NIE", nie_ok, 1.0, None, 4));
        push(
            r"\b\d{10}\b|\b\d{3}-\d{3}-\d{2}-\d{2}\b|\b\d{3}-\d{2}-\d{2}-\d{3}\b",
            typed("PL_NIP", nip_ok, 0.9, add_ctx(&mut contexts, r"\bnip\b"), 7),
        );
        push(
            r"\b[A-Za-z]{6}\d{2}[A-Za-z]\d{2}[A-Za-z]\d{3}[A-Za-z]\b",
            typed("IT_CF", codice_fiscale_ok, 1.0, None, 10),
        );
        push(r"\b\d{6}[ -]?\d{7}\b", typed("KR_RRN", rrn_ok, 1.0, None, 11));
        push(r"\b[STFGMstfgm]\d{7}[A-Za-z]\b", typed("SG_NRIC", sg_nric_ok, 0.95, None, 12));
        push(r"\b\d{17}[\dXx]\b", typed("CN_RIC", cn_ric_ok, 1.0, None, 13));
        push(r"\b[A-Z]{5}\d{4}[A-Z]\b", typed("IN_PAN", pan_ok, 1.0, None, 14));
        push(
            r"\b[2-9]\d{3}[ -]?\d{4}[ -]?\d{4}\b",
            typed("IN_AADHAAR", aadhaar_ok, 0.9,
                add_ctx(&mut contexts, r"\baadhaar\b|\baadhar\b|\buidai\b"), 15),
        );
        push(
            r"\b[A-CEGHJ-PR-TW-Z][A-CEGHJ-NPR-TW-Z][ ]?\d{2}[ ]?\d{2}[ ]?\d{2}[ ]?[A-D]\b",
            typed("UK_NINO", always, 0.9, None, 16),
        );
        push(
            r"\b\d[ -]?\d{4}[ -]?\d{5}[ -]?\d{2}[ -]?\d\b",
            typed("TH_NID", th_nid_ok, 1.0, None, 20),
        );
        push(r"\b[A-Z][12]\d{8}\b", typed("TW_NID", tw_nid_ok, 1.0, None, 21));
        push(r"\b\d{2,3}[ -]?\d{3}[ -]?\d{3}\b",
            typed("NZ_IRD", nz_ird_ok, 0.9, add_ctx(&mut contexts, r"\bird\b"), 22));
        push(r"\b784[ -]?\d{4}[ -]?\d{7}[ -]?\d\b", typed("AE_EID", ae_eid_ok, 1.0, None, 24));
        push(
            r"\b\d{6}-?\d{2}-?\d{4}\b",
            typed("MY_NRIC", my_nric_ok, 0.7,
                add_ctx(&mut contexts, r"\bnric\b|\bmykad\b|\bi/?c\b"), 27),
        );
        push(
            r"\b\d{3}-\d{3}-\d{3}-\d{3,5}\b|\b\d{3}-\d{3}-\d{3}\b",
            typed("PH_TIN", always, 0.6, add_ctx(&mut contexts, r"\btin\b"), 29),
        );
        push(
            r#"\bhttps://[^\s<>"'\)\]\}]+|\bhttp://[^\s<>"'\)\]\}]+|\bwww\.[^\s<>"'\)\]\}]+"#,
            typed("URL", always, 0.8, None, 30),
        );
        // the canonical AU-ID groupings (TFN 3-3-3, ABN 2-3-3-3, Medicare 4-5-[1]).
        push(r"\b\d{3}[ \-]\d{3}[ \-]\d{3}\b", Action::AuGroup { order: 103 });
        push(r"\b\d{2}[ \-]\d{3}[ \-]\d{3}[ \-]\d{3}\b", Action::AuGroup { order: 103 });
        push(
            r"\b\d{4}[ \-]\d{5}[ \-]\d\b|\b\d{4}[ \-]\d{5}\b",
            Action::AuGroup { order: 103 },
        );

        // the bare-digit family `\b\d{6,18}\b` is the last pattern; its accept fans out by run
        // length through `by_len` (every plain-digit AU + international ID).
        push(r"\b\d{6,18}\b", Action::DigitFamily);

        // ── compile every pattern into ONE DFA + the per-alternative action map ──
        let mut patterns: Vec<&str> = Vec::with_capacity(rows.len());
        let mut alt_action: Vec<Action> = Vec::new();
        for row in &rows {
            patterns.push(row.pattern);
            for _ in 0..=row.pattern.matches('|').count() {
                alt_action.push(row.action);
            }
        }
        // the patterns are static and known-good; on the impossible compile failure the sweep
        // matches nothing through the DFA and falls back to the byte validators, never panicking.
        let dfa = Dfa::compile(&patterns).unwrap_or_else(|e| {
            tracing::error!(error = %e, "pii detect: pattern set failed to compile");
            Dfa::empty()
        });
        debug_assert_eq!(alt_action.len(), dfa.alt_count(), "action map must align with DFA alts");

        // ── the active[256] union prefilter (NB membership): every DFA start byte ∪ the byte-parser
        //    triggers (IPv4/card/AU-phone at digits & `+`/`(`, IPv6 at hex/`:`, PEM `-`, url/assign
        //    `:`/`=`). A byte not here begins nothing — the prose is skipped with one array read. ──
        let mut active = [false; 256];
        for b in 0..=255u8 {
            if dfa.can_start(b) {
                active[b as usize] = true;
            }
        }
        for b in b'a'..=b'f' {
            active[b as usize] = true; // IPv6 hex
        }
        for b in b'A'..=b'F' {
            active[b as usize] = true;
        }
        for &b in b"+(:=-" {
            active[b as usize] = true; // phone / url-cred / assign / PEM / IPv6
        }

        Registry {
            dfa,
            alt_action,
            by_len,
            contexts,
            active,
        }
    })
}

// ── the byte validators (the shapes a finite automaton expresses awkwardly) ──

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// dotted-quad IPv4 from `i` (each octet 0–255), returning the end if word-bounded.
fn ipv4_at(t: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_word(t[i - 1]) {
        return None;
    }
    let n = t.len();
    let mut j = i;
    for k in 0..4 {
        let s = j;
        while j < n && t[j].is_ascii_digit() && j - s < 3 {
            j += 1;
        }
        if j == s {
            return None;
        }
        let v: u32 = std::str::from_utf8(&t[s..j]).ok()?.parse().ok()?;
        if v > 255 {
            return None;
        }
        if k < 3 {
            if j < n && t[j] == b'.' {
                j += 1;
            } else {
                return None;
            }
        }
    }
    if j < n && is_word(t[j]) {
        return None;
    }
    Some(j)
}

/// maximal `[0-9A-Fa-f:]` run from `i` that parses as an IPv6 address.
fn ipv6_at(t: &[u8], i: usize) -> Option<usize> {
    let hexc = |b: u8| b.is_ascii_hexdigit() || b == b':';
    if i > 0 && hexc(t[i - 1]) {
        return None; // not the run start
    }
    let n = t.len();
    let mut j = i;
    while j < n && hexc(t[j]) {
        j += 1;
    }
    let run = &t[i..j];
    if run.contains(&b':') && run.iter().any(u8::is_ascii_hexdigit) {
        if let Ok(s) = std::str::from_utf8(run) {
            if s.parse::<Ipv6Addr>().is_ok() {
                return Some(j);
            }
        }
    }
    None
}

/// credit-card candidate from `i`: 13–19 digits with at most one separator between digits, Luhn.
fn card_at(t: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_word(t[i - 1]) {
        return None;
    }
    let n = t.len();
    let mut j = i;
    let mut digits = 0usize;
    while j < n {
        if t[j].is_ascii_digit() {
            digits += 1;
            j += 1;
        } else if (t[j] == b' ' || t[j] == b'-')
            && j + 1 < n
            && t[j + 1].is_ascii_digit()
            && j > i
            && t[j - 1].is_ascii_digit()
        {
            j += 1; // a single separator between two digits
        } else {
            break;
        }
    }
    // trim a trailing separator (can't happen given the look-ahead, but keep the end on a digit)
    if (13..=19).contains(&digits) && (j == n || !is_word(t[j])) {
        let raw: String = t[i..j].iter().filter(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
        if luhn_ok(&raw) {
            return Some(j);
        }
    }
    None
}

/// AU phone from `i`: `(?:\+?61[\s\-]?|0)\(?[2-578]\)?(?:[\s\-]?\d){8}` then a word boundary.
fn phone_au_at(t: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_word(t[i - 1]) {
        return None;
    }
    let n = t.len();
    let sep = |b: u8| b == b' ' || b == b'\t' || b == b'-';
    let mut j = i;
    // prefix: +?61 [sep]?  |  0
    if t[j] == b'+' {
        j += 1;
    }
    if j + 1 < n && t[j] == b'6' && t[j + 1] == b'1' {
        j += 2;
        if j < n && sep(t[j]) {
            j += 1;
        }
    } else if t.get(i) == Some(&b'0') {
        j = i + 1;
    } else {
        return None;
    }
    if j < n && t[j] == b'(' {
        j += 1;
    }
    if j >= n || !matches!(t[j], b'2'..=b'5' | b'7' | b'8') {
        return None;
    }
    j += 1;
    if j < n && t[j] == b')' {
        j += 1;
    }
    // 8 × (optional separator + digit)
    for _ in 0..8 {
        if j < n && sep(t[j]) {
            j += 1;
        }
        if j < n && t[j].is_ascii_digit() {
            j += 1;
        } else {
            return None;
        }
    }
    if j < n && is_word(t[j]) {
        return None;
    }
    Some(j)
}

fn find_sub(h: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from + needle.len() > h.len() {
        return None;
    }
    h[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

/// a PEM block starting exactly at `i` (`-----BEGIN … -----END …-----`).
fn pem_at(t: &[u8], i: usize) -> Option<usize> {
    if !t[i..].starts_with(b"-----BEGIN ") {
        return None;
    }
    let e = find_sub(t, b"-----END ", i + 11)?;
    let c = find_sub(t, b"-----", e + 9)?;
    Some(c + 5)
}

/// the password span of a `scheme://user:PASS@host` whose `://` starts at `i`.
fn url_cred_at(t: &[u8], i: usize) -> Option<(usize, usize)> {
    if !t[i..].starts_with(b"://") {
        return None;
    }
    let n = t.len();
    let user = i + 3;
    let mut j = user;
    while j < n && !matches!(t[j], b':' | b'/' | b'@' | b' ' | b'\t' | b'\n' | b'\r') {
        j += 1;
    }
    if j > user && j < n && t[j] == b':' {
        let ps = j + 1;
        let mut k = ps;
        while k < n && !matches!(t[k], b'@' | b'/' | b' ' | b'\t' | b'\n' | b'\r') {
            k += 1;
        }
        if k < n && t[k] == b'@' && k - ps >= 3 {
            return Some((ps, k));
        }
    }
    None
}

const KW: &[&[u8]] = &[
    b"password", b"passwd", b"pwd", b"secret", b"token", b"apikey", b"api_key", b"api-key",
    b"accesskey", b"access_key", b"access-key", b"clientsecret", b"client_secret", b"client-secret",
    b"privatekey", b"private_key", b"private-key",
];

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// `keyword[:=]VALUE` whose `:`/`=` is at `i` → the VALUE span (≥6 bytes); keyword stays.
fn assign_at(t: &[u8], i: usize) -> Option<(usize, usize)> {
    // backward: identifier ending just before `i` (skipping spaces) must contain a credential word.
    let mut e = i;
    while e > 0 && matches!(t[e - 1], b' ' | b'\t') {
        e -= 1;
    }
    let mut s = e;
    while s > 0 && is_ident(t[s - 1]) {
        s -= 1;
    }
    if s == e {
        return None;
    }
    let token: Vec<u8> = t[s..e].iter().map(u8::to_ascii_lowercase).collect();
    if !KW.iter().any(|k| token.windows(k.len()).any(|w| w == *k)) {
        return None;
    }
    let n = t.len();
    let mut v = i + 1;
    while v < n && matches!(t[v], b' ' | b'\t') {
        v += 1;
    }
    if v < n && (t[v] == b'"' || t[v] == b'\'') {
        v += 1;
    }
    let vs = v;
    while v < n && !matches!(t[v], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'<' | b'>') {
        v += 1;
    }
    (v - vs >= 6).then_some((vs, v))
}

// ── the sweep ───────────────────────────────────────────────────────────────

/// `true` if the keyword matcher `idx` fires within [`CONTEXT_WINDOW`] of `[start,end)`
/// (the window is lowercased so the lowercased keyword patterns match case-insensitively).
fn context_hit(reg: &Registry, text: &str, start: usize, end: usize, idx: u16) -> bool {
    let re = &reg.contexts[idx as usize];
    let mut lo = start.saturating_sub(CONTEXT_WINDOW);
    while lo > 0 && !text.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = (end + CONTEXT_WINDOW).min(text.len());
    while hi < text.len() && !text.is_char_boundary(hi) {
        hi += 1;
    }
    let win: Vec<u8> = text[lo..hi].bytes().map(|b| b.to_ascii_lowercase()).collect();
    re.is_match(&win)
}

/// a word boundary at position `p` — between a word and a non-word byte (out of range = non-word).
fn wb_at(t: &[u8], p: usize) -> bool {
    let before = p > 0 && is_word(t[p - 1]);
    let after = p < t.len() && is_word(t[p]);
    before != after
}

/// emit a DFA hit `[i,end)` for alternative `action`, into the ordered table.
fn emit_action(
    reg: &Registry,
    text: &str,
    i: usize,
    end: usize,
    action: Action,
    out: &mut OMap<(u16, usize), Span>,
) {
    if !text.is_char_boundary(i) || !text.is_char_boundary(end) {
        return; // a byte matcher can split a multi-byte char (URL's `[^…]+`)
    }
    let s = &text[i..end];
    match action {
        Action::Typed {
            ty,
            validate,
            score,
            ctx,
            order,
        } => {
            if !validate(s) {
                return;
            }
            if let Some(c) = ctx {
                if !context_hit(reg, text, i, end, c) {
                    return;
                }
            }
            insert_with_ord(out, (order, i), Span::at(ty, i, end, score), first_merge);
        }
        Action::AuGroup { order } => {
            let nd = s.bytes().filter(u8::is_ascii_digit).count();
            let ty = if nd == 9 && tfn_ok(s) {
                "AU_TFN"
            } else if nd == 11 && abn_ok(s) {
                "AU_ABN"
            } else if (10..=11).contains(&nd) && medicare_ok(s) {
                "AU_MEDICARE"
            } else {
                return;
            };
            insert_with_ord(out, (order, i), Span::at(ty, i, end, 1.0), first_merge);
        }
        Action::DigitFamily => {
            // a bare `\d{len}` run — fan out by length through the dense-array `by_len` GET.
            let len = end - i;
            let Some(group) = reg.by_len.get(len) else {
                return;
            };
            let first = s.as_bytes()[0];
            for d in group {
                if !(d.leading)(first) || !(d.validate)(s) {
                    continue;
                }
                if let Some(c) = d.ctx {
                    if !context_hit(reg, text, i, end, c) {
                        continue;
                    }
                }
                insert_with_ord(out, (d.order, i), Span::at(d.ty, i, end, d.score), first_merge);
            }
        }
    }
}

/// Scan `text` for every deterministic identifier/credential in ONE web sweep.
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let reg = registry();
    let t = text.as_bytes();
    let n = t.len();
    // ordered by (emission order, start) — span-for-span the former per-pass order, no sort.
    let mut out: OMap<(u16, usize), Span> = OMap::new();
    let mut buf: Vec<(u32, usize)> = Vec::new();
    // per-alternative longest boundary-valid accept this position, as `end + 1` (0 = none). Reused
    // across the sweep; `touched` lists the alts to read out and reset, so the cost is O(accepts).
    let mut best: Vec<usize> = vec![0usize; reg.dfa.alt_count()];
    let mut touched: Vec<u32> = Vec::new();

    let mut i = 0;
    while i < n {
        let b = t[i];
        if !reg.active[b as usize] {
            i += 1;
            continue;
        }
        let mut maxend = i;

        // families 1+2 — the DFA: ONE (state,byte)→state GET per byte advances every pattern at
        // once. `run_at` collects each pattern that accepts a span starting at `i`; we keep, per
        // alternative, the longest accept whose start/end word-boundaries hold (the greedy match),
        // then dispatch its action. This is the transition-table form of the membership matcher.
        // Skip the run where the byte begins only `\b`-anchored patterns and this is not a
        // word-start — a mid-token digit can start nothing, so no re-walk (the digit-dense win).
        buf.clear();
        if !reg.dfa.must_be_word_start(b) || wb_at(t, i) {
            reg.dfa.run_at(t, i, &mut buf);
        }
        touched.clear();
        for &(alt, end) in &buf {
            // a boundary-failing accept is NOT a real match: it must not be emitted AND must not
            // extend the jump (else a valid match starting just inside it — `212)…` after a `(` —
            // would be skipped). Only boundary-valid accepts count.
            if (reg.dfa.needs_start_wb(alt) && !wb_at(t, i))
                || (reg.dfa.needs_end_wb(alt) && !wb_at(t, end))
            {
                continue;
            }
            maxend = maxend.max(end);
            let a = alt as usize;
            if best[a] == 0 {
                touched.push(alt);
            }
            if end + 1 > best[a] {
                best[a] = end + 1; // keep the longest boundary-valid accept (greedy semantics)
            }
        }
        for &alt in &touched {
            let a = alt as usize;
            let end = best[a] - 1;
            best[a] = 0; // reset for the next position
            if let Some(&action) = reg.alt_action.get(a) {
                emit_action(reg, text, i, end, action, &mut out);
            }
        }

        // family 3 — the byte validators (group-repetition shapes the DFA can't express), each at
        // its trigger byte.
        if b.is_ascii_digit() {
            if let Some(e) = ipv4_at(t, i) {
                insert_with_ord(&mut out, (230, i), Span::at("IP_ADDRESS", i, e, 0.9), first_merge);
                maxend = maxend.max(e);
            }
            if let Some(e) = card_at(t, i) {
                insert_with_ord(&mut out, (231, i), Span::at("CREDIT_CARD", i, e, 1.0), first_merge);
                maxend = maxend.max(e);
            }
        }
        if b == b'+' || b == b'0' || b == b'6' {
            if let Some(e) = phone_au_at(t, i) {
                insert_with_ord(&mut out, (232, i), Span::at("PHONE_NUMBER", i, e, 0.9), first_merge);
                maxend = maxend.max(e);
            }
        }
        if b.is_ascii_hexdigit() || b == b':' {
            if let Some(e) = ipv6_at(t, i) {
                insert_with_ord(&mut out, (233, i), Span::at("IP_ADDRESS", i, e, 0.9), first_merge);
                maxend = maxend.max(e);
            }
        }
        if b == b'-' {
            if let Some(e) = pem_at(t, i) {
                insert_with_ord(&mut out, (234, i), Span::at("PRIVATE_KEY", i, e, 1.0), first_merge);
                maxend = maxend.max(e);
            }
        }
        if b == b':' {
            if let Some((s, e)) = url_cred_at(t, i) {
                insert_with_ord(&mut out, (235, s), Span::at("SECRET", s, e, 1.0), first_merge);
            }
        }
        if b == b':' || b == b'=' {
            if let Some((s, e)) = assign_at(t, i) {
                insert_with_ord(&mut out, (236, s), Span::at("SECRET", s, e, 1.0), first_merge);
            }
        }

        // jump past the longest match at this start — every recognizer is `\b`-anchored or
        // literal-led, so nothing begins inside a matched token (one match per run, not per byte).
        i = if maxend > i { maxend } else { i + 1 };
    }

    out.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::scan;
    use crate::merge::{apply, merge_spans};

    fn kinds(text: &str) -> Vec<String> {
        scan(text).into_iter().map(|s| s.entity_type.into_owned()).collect()
    }
    fn has(text: &str, k: &str) -> bool {
        kinds(text).iter().any(|t| t == k)
    }
    fn red(text: &str) -> String {
        apply(text, &merge_spans(scan(text), text.len()))
    }

    #[test]
    fn email_and_ips() {
        assert!(has("mail jane.doe@example.com ok", "EMAIL_ADDRESS"));
        assert!(has("from 203.0.113.7 today", "IP_ADDRESS"));
        assert!(has("from 2001:db8::1 and fe80::1", "IP_ADDRESS"));
        // a MAC address / clock time / bare `::` are not IPv6.
        assert!(!has("mac 00:1A:2B:3C:4D:5E at 12:34:56 path ::", "IP_ADDRESS"));
    }

    #[test]
    fn phones_au_us_intl() {
        assert!(has("call 0412 345 678 or +61 3 9123 4567", "PHONE_NUMBER"));
        let n = kinds("415-555-1212 or (212) 867-5309 or +44 20 7946 0958")
            .iter()
            .filter(|k| *k == "PHONE_NUMBER")
            .count();
        assert!(n >= 3, "expected US+US+intl phones");
    }

    #[test]
    fn phone_embedded_in_digit_run_is_not_matched() {
        // the format-anchored win: a phone-shaped window inside a longer digit run is NOT a phone
        // (OLD's unanchored regex matched it — a false positive).
        assert!(!has("ref 4299 5504 5631 7236 done", "PHONE_NUMBER"));
    }

    #[test]
    fn au_ids_grouped_and_bare() {
        let k = kinds("TFN 123 456 782, ABN 51 824 753 556, alt 123456782");
        assert!(k.iter().any(|t| t == "AU_TFN"), "got {k:?}");
        assert!(k.iter().any(|t| t == "AU_ABN"), "got {k:?}");
    }

    #[test]
    fn ssn_shaped_is_not_labelled_au_tfn() {
        // the AU-ID correctness fix: a `3-2-4` SSN grouping is US_SSN, never AU_TFN (not a `3-3-3`
        // or bare run). `123-45-6789` is SSN-valid; it must not slip through as a TFN.
        let k = kinds("id 123-45-6789 end");
        assert!(k.iter().any(|t| t == "US_SSN"), "got {k:?}");
        assert!(!k.iter().any(|t| t == "AU_TFN"), "SSN-shaped must not be AU_TFN, got {k:?}");
    }

    #[test]
    fn credit_card_luhn() {
        assert!(has("card 4111 1111 1111 1111 ok", "CREDIT_CARD"));
        assert!(!has("num 4111 1111 1111 1112 no", "CREDIT_CARD")); // bad Luhn
    }

    #[test]
    fn secrets_keys_pem_jwt() {
        let t = "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA and ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00";
        assert_eq!(red(t).matches("[API_KEY]").count(), 2);
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXkt\n-----END OPENSSH PRIVATE KEY-----";
        assert_eq!(red(pem), "[PRIVATE_KEY]");
        assert!(red("tok eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w end")
            .contains("[JWT]"));
    }

    #[test]
    fn secret_assignments_and_prose() {
        let r = red("DB_PASSWORD=hunter2supersecret\napi_key: \"abcdef123456\"");
        assert!(!r.contains("hunter2supersecret"));
        assert!(!r.contains("abcdef123456"));
        assert!(r.contains("DB_PASSWORD=[SECRET]"));
        // a plain sentence with the word "secret" is not redacted.
        assert_eq!(red("the secret to success is persistence"), "the secret to success is persistence");
        // a connection-string password is redacted; here it is also email-shaped
        // (`s3cr3tpw@db.internal`), so in the unified scan the longer EMAIL span wins the merge —
        // the value is still hidden, which is what matters for redaction.
        let c = red("DATABASE_URL=postgres://app:s3cr3tpw@db.internal:5432/prod");
        assert!(!c.contains("s3cr3tpw"));
        assert!(c.contains("[EMAIL_ADDRESS]") || c.contains("[SECRET]"));
    }

    #[test]
    fn international_ids_and_context() {
        assert!(has("pay to GB82 WEST 1234 5698 7654 32 today", "IBAN"));
        assert!(has("ssn 123-45-6789 filed", "US_SSN"));
        assert!(has("see https://example.com/path?x=1 for more", "URL"));
        // structure-only IDs emit only near a keyword (Indonesia NIK).
        assert!(has("NIK 3201014501020003 verified", "ID_NIK"));
        assert!(!has("order 3201014501020003 shipped", "ID_NIK"));
    }
}

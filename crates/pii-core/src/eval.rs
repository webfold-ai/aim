//! Labeled evaluation dataset and P/R/F1 scoring utilities.
//!
//! Run `cargo run -p pii-svc --example eval` for a full report.

/// A labeled example: the text, the expected PII spans, category tags, and a human note.
pub struct EvalCase {
    pub text: String,
    pub expected: Vec<(String, usize, usize)>,
    pub tags: &'static [&'static str],
    pub note: &'static str,
}

fn sp(text: &str, needle: &str, etype: &str) -> (String, usize, usize) {
    let s = text
        .find(needle)
        .unwrap_or_else(|| panic!("eval span: needle {:?} not in {:?}", needle, text));
    (etype.to_string(), s, s + needle.len())
}

/// Accumulate `(tp, fp, fn_)` for **exact-match** span evaluation (i2b2 standard).
///
/// A predicted span is a TP iff `(entity_type, start, end)` matches a gold span exactly.
pub fn score_exact(
    gold: &[(String, usize, usize)],
    pred: &[(String, usize, usize)],
) -> (usize, usize, usize) {
    let mut matched = vec![false; gold.len()];
    let mut tp = 0usize;
    for p in pred {
        if let Some(i) = gold.iter().position(|g| g == p) {
            if !matched[i] {
                matched[i] = true;
                tp += 1;
            }
        }
    }
    let fp = pred.len() - tp;
    let fn_ = matched.iter().filter(|&&m| !m).count();
    (tp, fp, fn_)
}

/// Accumulate `(tp, fp, fn_)` for **overlap** span evaluation.
///
/// A predicted span is a TP iff it overlaps a gold span of the same entity type by at least
/// `min_frac` of the gold span's byte length. Used for the resonance pass where exact byte
/// boundaries are not guaranteed.
pub fn score_overlap(
    gold: &[(String, usize, usize)],
    pred: &[(String, usize, usize)],
    min_frac: f32,
) -> (usize, usize, usize) {
    let mut matched = vec![false; gold.len()];
    let mut tp = 0usize;
    for p in pred {
        for (i, g) in gold.iter().enumerate() {
            if matched[i] || p.0 != g.0 {
                continue;
            }
            let overlap_start = p.1.max(g.1);
            let overlap_end = p.2.min(g.2);
            if overlap_end > overlap_start {
                let frac = (overlap_end - overlap_start) as f32 / (g.2 - g.1) as f32;
                if frac >= min_frac {
                    matched[i] = true;
                    tp += 1;
                    break;
                }
            }
        }
    }
    let fp = pred.len() - tp;
    let fn_ = matched.iter().filter(|&&m| !m).count();
    (tp, fp, fn_)
}

/// Compute `(precision, recall, F1)` from accumulated counts.
pub fn f1(tp: usize, fp: usize, fn_: usize) -> (f32, f32, f32) {
    let p = if tp + fp == 0 { 1.0 } else { tp as f32 / (tp + fp) as f32 };
    let r = if tp + fn_ == 0 { 1.0 } else { tp as f32 / (tp + fn_) as f32 };
    let f = if p + r < f32::EPSILON { 0.0 } else { 2.0 * p * r / (p + r) };
    (p, r, f)
}

/// Build the full labeled evaluation dataset. All checksum-valid values are computed at runtime
/// using the same formulas as `intl.rs` so they stay correct if validators change.
#[allow(clippy::too_many_lines)]
pub fn eval_cases() -> Vec<EvalCase> {
    let mut cases: Vec<EvalCase> = Vec::new();

    macro_rules! pos {
        ($text:expr, $needle:expr, $etype:expr, [$($tag:expr),+], $note:expr) => {{
            let text: String = $text.to_string();
            let sp = sp(&text, $needle, $etype);
            cases.push(EvalCase {
                expected: vec![sp],
                text,
                tags: &[$($tag),+],
                note: $note,
            });
        }};
    }

    macro_rules! neg {
        ($text:expr, [$($tag:expr),+], $note:expr) => {
            cases.push(EvalCase {
                text: $text.to_string(),
                expected: vec![],
                tags: &[$($tag),+],
                note: $note,
            });
        };
    }

    // ── Category A — Structured PII (regex + checksum) ──────────────────────────────────────

    pos!("Contact jane.doe@acmecorp.com.au for the invoice.",
         "jane.doe@acmecorp.com.au", "EMAIL_ADDRESS", ["cat_a", "regex"],
         "email address in a sentence");

    pos!("Call us on 0412 345 678 today.",
         "0412 345 678", "PHONE_NUMBER", ["cat_a", "regex"],
         "AU mobile phone grouped format");

    pos!("Office line: +61 3 9876 5432.",
         "+61 3 9876 5432", "PHONE_NUMBER", ["cat_a", "regex"],
         "AU landline in E.164 format");

    pos!("Reach us at +1 415-555-1212.",
         "+1 415-555-1212", "PHONE_NUMBER", ["cat_a", "regex"],
         "US phone in E.164 — scanner captures full +1 prefix");

    pos!("TFN 123 456 782 on record.",
         "123 456 782", "AU_TFN", ["cat_a", "regex"],
         "AU TFN — ATO published valid example");

    pos!("ABN 51 824 753 556 registered.",
         "51 824 753 556", "AU_ABN", ["cat_a", "regex"],
         "AU ABN grouped");

    // Medicare: 4+5+1 digits; check = W·d[0..8] mod 10 == d[8], IRN = d[9]. Valid: d[8]=0, IRN=1.
    pos!("Medicare: 2123 45670 1.",
         "2123 45670 1", "AU_MEDICARE", ["cat_a", "regex"],
         "AU Medicare 10-digit with IRN (Σ=170, 170%10=0=d[8])");

    pos!("Visa 4111 1111 1111 1111 expires 12/26.",
         "4111 1111 1111 1111", "CREDIT_CARD", ["cat_a", "regex"],
         "Visa test card — Luhn valid");

    pos!("MC 5500 0000 0000 0004 issued.",
         "5500 0000 0000 0004", "CREDIT_CARD", ["cat_a", "regex"],
         "Mastercard test card — Luhn valid");

    pos!("SSN 219-09-9999 on file.",
         "219-09-9999", "US_SSN", ["cat_a", "regex"],
         "US SSN — valid area/group/serial");

    pos!("Pay to GB82 WEST 1234 5698 7654 32.",
         "GB82 WEST 1234 5698 7654 32", "IBAN", ["cat_a", "regex"],
         "GB IBAN — canonical Wikipedia example");

    pos!("NHS number 401 023 2137.",
         "401 023 2137", "UK_NHS", ["cat_a", "regex"],
         "UK NHS mod-11 valid (Σ=92, 11-92%11=7=d[9])");

    pos!("NRIC: S1234567D issued.",
         "S1234567D", "SG_NRIC", ["cat_a", "regex"],
         "SG NRIC S-prefix mod-11 valid (Σ=106, 106%11=7→D)");

    pos!("Taiwan ID: A123456789.",
         "A123456789", "TW_NID", ["cat_a", "regex"],
         "Taiwan NID — known valid from intl test");

    pos!("Codice fiscale RSSMRA85T10A562S.",
         "RSSMRA85T10A562S", "IT_CF", ["cat_a", "regex"],
         "IT Codice Fiscale — roundtrip-computed check char S");

    pos!("DNI: 12345678Z valid.",
         "12345678Z", "ES_DNI", ["cat_a", "regex"],
         "ES DNI — 12345678 mod23=14 → Z");

    pos!("NINO AB 12 34 56 A issued.",
         "AB 12 34 56 A", "UK_NINO", ["cat_a", "regex"],
         "UK NINO — structural pattern only, no checksum");

    pos!("In PAN: ABCDE1234F on file.",
         "ABCDE1234F", "IN_PAN", ["cat_a", "regex"],
         "IN PAN — structural 5UC+4dig+1UC");

    // KR RRN: W=[2,3,4,5,6,7,8,9,2,3,4,5], base=[9,0,0,1,0,1,1,2,3,4,5,6]
    // Σ=124, check=(11-124%11)%10=8 → "900101-1234568"
    {
        const W: [u32; 12] = [2, 3, 4, 5, 6, 7, 8, 9, 2, 3, 4, 5];
        let base: [u32; 12] = [9, 0, 0, 1, 0, 1, 1, 2, 3, 4, 5, 6];
        let sum: u32 = (0..12).map(|i| base[i] * W[i]).sum();
        let check = (11 - sum % 11) % 10;
        let rrn: String = base.iter().chain(std::iter::once(&check))
            .map(|&d| char::from_digit(d, 10).unwrap())
            .collect();
        let rrn_fmt = format!("{}-{}", &rrn[..6], &rrn[6..]);
        let text = format!("RRN: {rrn_fmt} verified.");
        let spn = sp(&text, &rrn_fmt, "KR_RRN");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "KR RRN mod-11 valid (Σ=124, check=8)",
        });
    }

    // FR NIR: body=1_841_275_108_005 (13 digits), key=97−(body%97) → two-digit check appended.
    {
        let body: u64 = 1_841_275_108_005;
        let key = 97 - (body % 97);
        let nir = format!("{body:013}{key:02}");
        let text = format!("NIR: {nir} enregistré.");
        let spn = sp(&text, &nir, "FR_NIR");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "FR NIR mod-97 valid (body=1_841_275_108_005)",
        });
    }

    // TH NID: base=[1,1,0,1,7,0,0,3,0,1,2,3], W=13−i, check=(11−Σ%11)%10
    // Σ=132, check=(11−0)%10=1 → "1101700301231"
    {
        let base: [u32; 12] = [1, 1, 0, 1, 7, 0, 0, 3, 0, 1, 2, 3];
        let sum: u32 = (0..12).map(|i| base[i] * (13 - i as u32)).sum();
        let check = (11 - sum % 11) % 10;
        let nid: String = base.iter().chain(std::iter::once(&check))
            .map(|&d| char::from_digit(d, 10).unwrap())
            .collect();
        let text = format!("Thai ID: {nid}.");
        let spn = sp(&text, &nid, "TH_NID");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "TH NID mod-11 valid (Σ=132, check=1)",
        });
    }

    // CN RIC: base 17 digits, check via ISO 7064 MOD 11-2 (MAP="10X98765432")
    // sum=167, 167%11=2 → MAP[2]='X' → "11010519491231002X"
    {
        const W: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
        const MAP: &[u8; 11] = b"10X98765432";
        let base: [u32; 17] = [1, 1, 0, 1, 0, 5, 1, 9, 4, 9, 1, 2, 3, 1, 0, 0, 2];
        let sum: u32 = (0..17).map(|i| base[i] * W[i]).sum();
        let mut ric: String = base.iter().map(|&d| char::from_digit(d, 10).unwrap()).collect();
        ric.push(MAP[(sum % 11) as usize] as char);
        let text = format!("RIC: {ric}.");
        let spn = sp(&text, &ric, "CN_RIC");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "CN RIC ISO 7064 MOD 11-2 (sum=167, 167%11=2 → X)",
        });
    }

    // TR TCKN: d[0..8]=[1,0,2,0,3,0,4,0,5], d[9]=(odd*7+100−even)%10, d[10]=Σd[0..10]%10
    // keyword: "kimlik"
    {
        let mut d: [u32; 11] = [1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 0];
        let odd = d[0] + d[2] + d[4] + d[6] + d[8];
        let even = d[1] + d[3] + d[5] + d[7];
        d[9] = (odd * 7 + 100 - even) % 10;
        d[10] = d[..10].iter().sum::<u32>() % 10;
        let tckn: String = d.iter().map(|&x| char::from_digit(x, 10).unwrap()).collect();
        let text = format!("Kimlik no: {tckn}.");
        let spn = sp(&text, &tckn, "TR_TCKN");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "TR TCKN with kimlik keyword (d[9]=5, d[10]=0)",
        });
    }

    // PL PESEL: W=[1,3,7,9,1,3,7,9,1,3], base=[4,4,0,5,1,4,0,1,4,5]
    // Σ=102, check=(10−102%10)%10=8 → "44051401458"  keyword: "pesel"
    {
        const W: [u32; 10] = [1, 3, 7, 9, 1, 3, 7, 9, 1, 3];
        let base: [u32; 10] = [4, 4, 0, 5, 1, 4, 0, 1, 4, 5];
        let sum: u32 = (0..10).map(|i| base[i] * W[i]).sum();
        let check = (10 - sum % 10) % 10;
        let pesel: String = base.iter().chain(std::iter::once(&check))
            .map(|&d| char::from_digit(d, 10).unwrap())
            .collect();
        let text = format!("PESEL: {pesel}.");
        let spn = sp(&text, &pesel, "PL_PESEL");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "PL PESEL with pesel keyword (Σ=102, check=8)",
        });
    }

    // JP MyNumber: d[0..11]=[3,1,2,6,0,5,4,0,0,9,1], Σ with q=n+1 (n≤6) / n−5 (n>6)
    // Σ=137, r=5, check=11−5=6 → "312605400916"  keyword: "individual number"
    {
        let mut d: [u32; 12] = [3, 1, 2, 6, 0, 5, 4, 0, 0, 9, 1, 0];
        let mut sum = 0u32;
        for n in 1u32..=11 {
            let q = if n <= 6 { n + 1 } else { n - 5 };
            sum += d[(11 - n) as usize] * q;
        }
        let r = sum % 11;
        d[11] = if r <= 1 { 0 } else { 11 - r };
        let my_num: String = d.iter().map(|&x| char::from_digit(x, 10).unwrap()).collect();
        let text = format!("Individual number: {my_num}.");
        let spn = sp(&text, &my_num, "JP_MYNUMBER");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "JP MyNumber with keyword (Σ=137, r=5, check=6)",
        });
    }

    // IN AADHAAR: Verhoeff check. base=[2,3,4,1,9,8,7,6,5,0,1], check=INV[c] after full walk.
    // keyword: "aadhaar"
    {
        #[rustfmt::skip]
        const D: [[usize; 10]; 10] = [
            [0,1,2,3,4,5,6,7,8,9],[1,2,3,4,0,6,7,8,9,5],[2,3,4,0,1,7,8,9,5,6],
            [3,4,0,1,2,8,9,5,6,7],[4,0,1,2,3,9,5,6,7,8],[5,9,8,7,6,0,4,3,2,1],
            [6,5,9,8,7,1,0,4,3,2],[7,6,5,9,8,2,1,0,4,3],[8,7,6,5,9,3,2,1,0,4],
            [9,8,7,6,5,4,3,2,1,0],
        ];
        #[rustfmt::skip]
        const P: [[usize; 10]; 8] = [
            [0,1,2,3,4,5,6,7,8,9],[1,5,7,6,2,8,3,0,9,4],[5,8,0,3,7,9,6,1,4,2],
            [8,9,1,6,0,4,3,5,2,7],[9,4,5,3,1,2,6,8,7,0],[4,2,8,6,5,7,3,9,0,1],
            [2,7,9,3,8,0,6,4,1,5],[7,0,4,6,9,1,3,2,5,8],
        ];
        const INV: [usize; 10] = [0, 4, 3, 2, 1, 5, 6, 7, 8, 9];
        let base: [usize; 11] = [2, 3, 4, 1, 9, 8, 7, 6, 5, 0, 1];
        let mut c = 0usize;
        for (i, &v) in base.iter().rev().enumerate() {
            c = D[c][P[(i + 1) % 8][v]];
        }
        let check = INV[c];
        let uid: String = base.iter().chain(std::iter::once(&check))
            .map(|&d| char::from_digit(d as u32, 10).unwrap())
            .collect();
        let text = format!("Aadhaar UID: {uid}.");
        let spn = sp(&text, &uid, "IN_AADHAAR");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_a", "regex"],
            note: "IN Aadhaar with aadhaar keyword (Verhoeff check)",
        });
    }

    // Category A negatives ─────────────────────────────────────────────────────────────────────

    // Area 666 is explicitly rejected by ssn_ok (along with 000 and 900+).
    neg!("Ref 666-45-6789 processed.",
         ["cat_a", "negative"],
         "SSN area 666 — rejected by ssn_ok, should not match US_SSN");

    neg!("count: 1234567890",
         ["cat_a", "negative"],
         "9 digits that fail TFN/ABN/etc checksums — no match expected");

    neg!("4111 1111 1111 1112",
         ["cat_a", "negative"],
         "Luhn-invalid Visa-shaped number — should not match CREDIT_CARD");

    neg!("order 3201014501020003 shipped",
         ["cat_a", "negative"],
         "16-digit run without NIK keyword — ID_NIK should not fire");

    neg!("Call 12:34:56 to confirm.",
         ["cat_a", "negative"],
         "Colon-separated time string should not match any identifier");

    neg!("Result: 1234 (ref AB12 3456 7890)",
         ["cat_a", "negative"],
         "UK VAT-shaped GB number but not a valid IBAN (length < 20)");

    // ── Category B — Credentials ──────────────────────────────────────────────────────────────

    pos!("Set ANTHROPIC_KEY=sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA in env.",
         "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAA", "API_KEY", ["cat_b", "regex"],
         "Anthropic API key sk-ant- prefix (≥20 suffix chars)");

    // "PAT" is not in the credential keyword list — assign_at won't fire here.
    pos!("GitHub PAT: ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00 issued.",
         "ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00", "API_KEY", ["cat_b", "regex"],
         "GitHub PAT ghp_ prefix (PAT is not a KW so assign_at doesn't shadow API_KEY)");

    pos!("Auth: eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w ok.",
         "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w", "JWT",
         ["cat_b", "regex"],
         "JWT three-part base64 token");

    pos!("export HF_TOKEN=hf_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
         "hf_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "API_KEY", ["cat_b", "regex"],
         "HuggingFace hf_ prefix token (≥30 alphanumeric suffix)");

    // PEM key block
    {
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXkt\n-----END OPENSSH PRIVATE KEY-----";
        let text = format!("Key file:\n{pem}\n");
        let spn = sp(&text, pem, "PRIVATE_KEY");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_b", "regex"],
            note: "PEM OPENSSH private key block",
        });
    }

    // URL credential (postgres://user:PASS@localhost — localhost has no dot so no email match)
    {
        let text = "Connect via postgres://admin:secr3tpassword@localhost:5432/prod.".to_string();
        let spn = sp(&text, "secr3tpassword", "SECRET");
        cases.push(EvalCase {
            expected: vec![spn],
            text,
            tags: &["cat_b", "regex"],
            note: "URL credential — password extracted from scheme://user:PASS@host",
        });
    }

    pos!("DB_PASSWORD=hunter2supersecret",
         "hunter2supersecret", "SECRET", ["cat_b", "regex"],
         "Env-var keyword=value assignment (≥6 chars)");

    pos!("api_key: \"abcdef123456\"",
         "abcdef123456", "SECRET", ["cat_b", "regex"],
         "Quoted key: value assignment");

    // Category B negatives ─────────────────────────────────────────────────────────────────────

    neg!("the secret to success is persistence",
         ["cat_b", "negative"],
         "Prose with 'secret' — no assignment separator, should not fire");

    neg!("password: null",
         ["cat_b", "negative"],
         "'null' value is 4 chars < 6 — assign_at should reject it");

    neg!("Set API_KEY to the value from the vault.",
         ["cat_b", "negative"],
         "API_KEY prose description — no := separator, should not fire");

    // assign_at stops scan at '<', so '<env.PW>' has 0 bytes before '<' — value too short.
    neg!("PASSWORD=<env.PW>",
         ["cat_b", "negative"],
         "Shell substitution with < > — assign_at stops at '<', value length 0 < 6");

    // ── Category C — Resonance (entropy-based secret detection) ──────────────────────────────

    // These unknwon-prefix keys have no recognisable pattern — only the resonance pass catches them.
    pos!("the operator recorded zztok-9Qf2KpW7xN4mB1vR3tY6bH1cQ for the file",
         "zztok-9Qf2KpW7xN4mB1vR3tY6bH1cQ", "SECRET", ["cat_c", "resonance"],
         "Unknown-prefix API key — high entropy, no regex prefix");

    pos!("bearer PROD-D8gXpq7Zm3kR5nWv2cJ6tL9bE1yFhAu embedded in request",
         "PROD-D8gXpq7Zm3kR5nWv2cJ6tL9bE1yFhAu", "SECRET", ["cat_c", "resonance"],
         "Unknown bearer token — high entropy, no known prefix");

    // 40-char hex credential (similar length/entropy to a git SHA but in a credential context)
    pos!("credential fingerprint: a3f7c2b8d1e4f9a6c3b2d1e4f9a6c3b2d1e4f9a6",
         "a3f7c2b8d1e4f9a6c3b2d1e4f9a6c3b2d1e4f9a6", "SECRET", ["cat_c", "resonance"],
         "40-char hex credential — high entropy hex run");

    // Category C negatives (false-positive probes) ─────────────────────────────────────────────

    // Verbatim ENGLISH_PROSE — the model has seen all these 8-grams; expect zero findings.
    neg!(crate::resonance::ENGLISH_PROSE,
         ["cat_c", "resonance", "negative"],
         "Verbatim training prose — model has seen all 8-grams; any finding is a FP");

    // UUID: high entropy but structurally common; may be a FP — reported, not hidden.
    neg!("Request ID: 550e8400-e29b-41d4-a716-446655440000 processed.",
         ["cat_c", "resonance", "negative"],
         "UUID — high entropy but ubiquitous; FP here documents resonance's precision limit");

    // SHA-256 hex: expected FP (known hard case for entropy-threshold detectors).
    neg!("Checksum: a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3 ok.",
         ["cat_c", "resonance", "negative"],
         "SHA-256 hex — EXPECTED false positive from resonance; documents known limitation");

    // Held-out English prose (not in ENGLISH_PROSE seed).
    neg!("The tribunal reviewed the application and found no grounds for dismissal.",
         ["cat_c", "resonance", "negative"],
         "Held-out natural English prose — should produce no resonance findings");

    // Low-entropy repeating string.
    neg!("Token: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.",
         ["cat_c", "resonance", "negative"],
         "All-same-char long token — low entropy, should not fire resonance");

    cases
}

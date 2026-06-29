//! `cargo run -p pii-svc --example piibench -- ~/Workspace/pii-bench/pii_datasets`
//!
//! Scores the regex+checksum pass against PIIBench raw datasets (ai4privacy_400k,
//! gretel_finance) on the entity types our engine explicitly supports.
//! Both gold labels and engine predictions are normalised to canonical names so the
//! type-aware `score_overlap` function can match them.

use pii_core::{
    eval::{f1, score_overlap},
    Engine, PassConfig,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

// ── Canonical type names (used for scoring on both sides) ────────────────────────────────────────

const SUPPORTED_REGEX: &[&str] = &[
    "EMAIL", "CREDIT_CARD", "SSN", "IBAN", "IP_ADDRESS", "PHONE_NUMBER", "CREDENTIAL", "API_KEY",
];

const SUPPORTED_NER: &[&str] = &[
    "EMAIL", "CREDIT_CARD", "SSN", "IBAN", "IP_ADDRESS", "PHONE_NUMBER", "CREDENTIAL", "API_KEY",
    "PERSON", "ADDRESS", "ORG",
];

/// Map the engine's emitted entity_type to a canonical benchmark name.
fn canon_engine(t: &str, ner_mode: bool) -> Option<&'static str> {
    match t {
        // regex pass types
        "EMAIL_ADDRESS" => Some("EMAIL"),
        "CREDIT_CARD"   => Some("CREDIT_CARD"),
        "US_SSN"        => Some("SSN"),
        "IBAN"          => Some("IBAN"),
        "IP_ADDRESS"    => Some("IP_ADDRESS"),
        "PHONE_NUMBER"  => Some("PHONE_NUMBER"),
        "SECRET"        => Some("CREDENTIAL"),
        "API_KEY"       => Some("API_KEY"),
        // NER-produced structural types (pass-through when ner_mode)
        "PERSON" | "NAME"                    if ner_mode => Some("PERSON"),
        "ADDRESS" | "STREET_ADDRESS"         if ner_mode => Some("ADDRESS"),
        "ORG" | "ORGANIZATION" | "COMPANY"   if ner_mode => Some("ORG"),
        // NER may also emit these with different capitalisation
        "EMAIL"         if ner_mode => Some("EMAIL"),
        "SSN"           if ner_mode => Some("SSN"),
        "CREDENTIAL" | "PASSWORD" if ner_mode => Some("CREDENTIAL"),
        _ => None,
    }
}

/// Map an ai4privacy label to a canonical benchmark name.
fn canon_ai4privacy(label: &str, ner_mode: bool) -> Option<&'static str> {
    match label {
        "EMAIL"           => Some("EMAIL"),
        "CREDITCARDNUMBER" => Some("CREDIT_CARD"),
        "SOCIALNUM"       => Some("SSN"),
        "IBAN"            => Some("IBAN"),
        "IPADDRESS"       => Some("IP_ADDRESS"),
        "TELEPHONENUM"    => Some("PHONE_NUMBER"),
        "PASSWORD"        => Some("CREDENTIAL"),
        "GIVENNAME" | "SURNAME" | "FULLNAME" if ner_mode => Some("PERSON"),
        "STREET" | "BUILDINGNUM" | "CITY" | "COUNTY" | "STATE" | "ZIPCODE" | "COUNTRY"
                          if ner_mode => Some("ADDRESS"),
        _ => None,
    }
}

/// Map a gretel_finance label to a canonical benchmark name.
fn canon_gretel(label: &str, ner_mode: bool) -> Option<&'static str> {
    match label {
        "email"                          => Some("EMAIL"),
        "credit_card_number" | "credit_card" => Some("CREDIT_CARD"),
        "ssn"                            => Some("SSN"),
        "iban" | "bban"                  => Some("IBAN"),
        "ipv4" | "ipv6" | "ip_address"  => Some("IP_ADDRESS"),
        "phone_number" | "phone"         => Some("PHONE_NUMBER"),
        "password"                       => Some("CREDENTIAL"),
        "api_key"                        => Some("API_KEY"),
        "name" | "first_name" | "last_name" if ner_mode => Some("PERSON"),
        "street_address"                 if ner_mode => Some("ADDRESS"),
        "company" | "company_name"       if ner_mode => Some("ORG"),
        _ => None,
    }
}

// ── Dataset loaders ──────────────────────────────────────────────────────────────────────────────

struct Row {
    text: String,
    gold: Vec<(String, usize, usize)>, // (canonical_type, start_byte, end_byte)
    source: &'static str,
}

fn load_ai4privacy(dir: &Path, limit: usize, ner_mode: bool) -> Vec<Row> {
    let path = dir.join("ai4privacy_400k/train.jsonl");
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => { eprintln!("  ai4privacy: {e} (skipping)"); return vec![]; }
    };
    let mut rows = Vec::new();
    for line in BufReader::new(file).lines() {
        if rows.len() >= limit { break; }
        let line = line.unwrap();
        let v: Value = match serde_json::from_str(&line) { Ok(v) => v, _ => continue };
        let text = match v["source_text"].as_str() { Some(t) => t.to_string(), None => continue };
        let mask = match v["privacy_mask"].as_array() { Some(m) => m, None => continue };
        if mask.is_empty() { continue; }

        let gold: Vec<_> = mask.iter().filter_map(|span| {
            let label = span["label"].as_str()?;
            let canon = canon_ai4privacy(label, ner_mode)?;
            let start = span["start"].as_u64()? as usize;
            let end   = span["end"].as_u64()? as usize;
            if start < end && end <= text.len() { Some((canon.to_string(), start, end)) } else { None }
        }).collect();

        if gold.is_empty() { continue; }
        rows.push(Row { text, gold, source: "ai4privacy" });
    }
    rows
}

fn load_gretel(dir: &Path, limit: usize, ner_mode: bool) -> Vec<Row> {
    let path = dir.join("gretel_finance/train.jsonl");
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => { eprintln!("  gretel: {e} (skipping)"); return vec![]; }
    };
    let mut rows = Vec::new();
    for line in BufReader::new(file).lines() {
        if rows.len() >= limit { break; }
        let line = line.unwrap();
        let v: Value = match serde_json::from_str(&line) { Ok(v) => v, _ => continue };
        let text = match v["generated_text"].as_str() { Some(t) => t.to_string(), None => continue };
        let spans_raw = v["pii_spans"].as_str().unwrap_or("[]");
        let spans: Value = serde_json::from_str(spans_raw).unwrap_or(Value::Array(vec![]));
        let spans = match spans.as_array() { Some(a) => a, None => continue };

        let gold: Vec<_> = spans.iter().filter_map(|span| {
            let label = span["label"].as_str()?;
            let canon = canon_gretel(label, ner_mode)?;
            let start = span["start"].as_u64()? as usize;
            let end   = span["end"].as_u64()? as usize;
            if start < end && end <= text.len() { Some((canon.to_string(), start, end)) } else { None }
        }).collect();

        if gold.is_empty() { continue; }
        rows.push(Row { text, gold, source: "gretel" });
    }
    rows
}

// ── Main ─────────────────────────────────────────────────────────────────────────────────────────

fn score_rows(rows: &[Row], engine: &Engine, supported: &[&str], ner_mode: bool)
    -> (HashMap<String, (usize, usize, usize)>, (usize, usize, usize), HashMap<String, (usize, usize, usize)>)
{
    let mut type_counts: HashMap<String, (usize, usize, usize)> = supported.iter()
        .map(|&t| (t.to_string(), (0usize, 0usize, 0usize)))
        .collect();
    let mut agg = (0usize, 0usize, 0usize);
    let mut src_counts: HashMap<String, (usize, usize, usize)> = HashMap::new();

    for row in rows {
        let pred_all: Vec<(String, usize, usize)> = engine
            .redact(&row.text)
            .findings
            .into_iter()
            .filter_map(|f| canon_engine(&f.entity_type, ner_mode).map(|c| (c.to_string(), f.start, f.end)))
            .collect();

        for &typ in supported {
            let gold_t: Vec<_> = row.gold.iter().filter(|(t,_,_)| t == typ).cloned().collect();
            let pred_t: Vec<_> = pred_all.iter().filter(|(t,_,_)| t == typ).cloned().collect();
            let (tp, fp, fn_) = score_overlap(&gold_t, &pred_t, 0.80);
            let e = type_counts.get_mut(typ).unwrap();
            e.0 += tp; e.1 += fp; e.2 += fn_;
        }

        let gold_sup: Vec<_> = row.gold.iter()
            .filter(|(t,_,_)| supported.contains(&t.as_str()))
            .cloned().collect();
        let (tp, fp, fn_) = score_overlap(&gold_sup, &pred_all, 0.80);
        agg.0 += tp; agg.1 += fp; agg.2 += fn_;

        let sc = src_counts.entry(row.source.to_string()).or_default();
        sc.0 += tp; sc.1 += fp; sc.2 += fn_;
    }
    (type_counts, agg, src_counts)
}

fn print_table(label: &str, supported: &[&str],
               type_counts: &HashMap<String, (usize, usize, usize)>,
               agg: (usize, usize, usize),
               src_counts: &HashMap<String, (usize, usize, usize)>)
{
    println!("── {label} ──");
    println!("  {:<16} {:>8} {:>8} {:>8}   {:>6} {:>6} {:>6}",
             "Type", "TP", "FP", "FN", "P", "R", "F1");
    println!("  {}", "─".repeat(68));
    for &typ in supported {
        let (tp, fp, fn_) = type_counts[typ];
        if tp + fp + fn_ == 0 { continue; }
        let (p, r, f) = f1(tp, fp, fn_);
        println!("  {:<16} {:>8} {:>8} {:>8}   {:>6.3} {:>6.3} {:>6.3}",
                 typ, tp, fp, fn_, p, r, f);
    }
    println!("  {}", "─".repeat(68));
    let (tp, fp, fn_) = agg;
    let (p, r, f) = f1(tp, fp, fn_);
    println!("  {:<16} {:>8} {:>8} {:>8}   {:>6.3} {:>6.3} {:>6.3}",
             "AGGREGATE", tp, fp, fn_, p, r, f);
    println!();
    let mut src_vec: Vec<_> = src_counts.iter().collect();
    src_vec.sort_by_key(|(s,_)| s.clone());
    for (src, (tp, fp, fn_)) in &src_vec {
        let (p, r, f) = f1(*tp, *fp, *fn_);
        println!("    {src:<16}  P={p:.3}  R={r:.3}  F1={f:.3}");
    }
    println!();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ner_mode = args.iter().any(|a| a == "--ner");
    // --sample N caps rows per dataset for the (slow) NER pass; default 500
    let ner_sample: usize = args.windows(2)
        .find(|w| w[0] == "--sample")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(500);
    let bench_dir: PathBuf = args.iter().skip(1)
        .find(|a| !a.starts_with('-') && a.parse::<usize>().is_err())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(home).join("Workspace/pii-bench/pii_datasets")
        });

    let regex_engine = Engine::new(
        PassConfig { regex: true, ner: false, identity: false, resonance: false },
        None, None,
    );
    let ner_engine = if ner_mode {
        let e = Engine::from_env();
        eprintln!("[BENCH] NER engine built — song active: {}", e.ner_song_active());
        Some(e)
    } else {
        None
    };

    let mode_str = if ner_mode { "regex + NER (song)" } else { "regex+checksum" };
    println!("PIIBench evaluation — {mode_str}");
    println!("Data: {}", bench_dir.display());
    println!();

    let regex_rows = {
        let mut r = Vec::new();
        r.extend(load_ai4privacy(&bench_dir, 5_000, false));
        r.extend(load_gretel(&bench_dir, usize::MAX, false));
        r
    };

    let ner_rows = if ner_mode {
        let mut r = Vec::new();
        r.extend(load_ai4privacy(&bench_dir, ner_sample, true));
        r.extend(load_gretel(&bench_dir, ner_sample, true));
        r
    } else {
        vec![]
    };

    println!("Loaded {} rows (regex scope), {} rows (NER scope)",
             regex_rows.len(), ner_rows.len());
    println!();

    // ── Regex pass ─────────────────────────────────────────────────────────────────────────────
    let (rtc, ragg, rsrc) = score_rows(&regex_rows, &regex_engine, SUPPORTED_REGEX, false);
    print_table("Regex + checksum pass", SUPPORTED_REGEX, &rtc, ragg, &rsrc);

    // ── NER pass ───────────────────────────────────────────────────────────────────────────────
    if let Some(ref ne) = ner_engine {
        let (ntc, nagg, nsrc) = score_rows(&ner_rows, ne, SUPPORTED_NER, true);
        print_table("Regex + NER pass (song SmolLM2-135M)", SUPPORTED_NER, &ntc, nagg, &nsrc);

        println!("  ┌─ SOTA comparison ────────────────────────────────────────────────────────┐");
        println!("  │  Presidio        F1=0.139  PIIBench full (48 types, cross-domain)       │");
        println!("  │  GLiNER2-PII     F1=0.471  SPY benchmark (7 types, legal+medical)       │");
        {
            let (_, _, f) = f1(ragg.0, ragg.1, ragg.2);
            println!("  │  pii-svc regex   F1={f:.3}  PIIBench raw ({} types)                    │",
                     SUPPORTED_REGEX.len());
        }
        {
            let (_, _, f) = f1(nagg.0, nagg.1, nagg.2);
            println!("  │  pii-svc +NER    F1={f:.3}  PIIBench raw ({} types, regex+song NER)  │",
                     SUPPORTED_NER.len());
        }
        println!("  └──────────────────────────────────────────────────────────────────────────┘");
    } else {
        println!("  ┌─ SOTA comparison ────────────────────────────────────────────────────────┐");
        println!("  │  Presidio        F1=0.139  PIIBench full (48 types, cross-domain)       │");
        println!("  │  GLiNER2-PII     F1=0.471  SPY benchmark (7 types, legal+medical)       │");
        {
            let (_, _, f) = f1(ragg.0, ragg.1, ragg.2);
            println!("  │  pii-svc regex   F1={f:.3}  PIIBench raw ({} types)                    │",
                     SUPPORTED_REGEX.len());
        }
        println!("  │  (run with --ner for song NER results)                                  │");
        println!("  └──────────────────────────────────────────────────────────────────────────┘");
        println!();
        println!("  Notes:");
        println!("  · Scoring: ≥80% byte-overlap");
        println!("  · ai4privacy_400k: 5 000-row sample  ·  gretel_finance: full dataset");
    }
}

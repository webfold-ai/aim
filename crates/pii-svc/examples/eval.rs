//! `cargo run -p pii-svc --example eval`
//!
//! Runs every eval case through the appropriate pass, prints a P/R/F1 table per category,
//! and shows a false-positive breakdown. Does NOT exit non-zero on failures — diagnostic only.

use pii_core::{
    eval::{eval_cases, f1, score_exact, score_overlap, EvalCase},
    resonance, Engine, PassConfig,
};

fn findings(engine: &Engine, text: &str) -> Vec<(String, usize, usize)> {
    engine
        .redact(text)
        .findings
        .into_iter()
        .map(|f| (f.entity_type, f.start, f.end))
        .collect()
}

fn header(title: &str) {
    println!();
    println!("── {title} {}", "─".repeat(64usize.saturating_sub(title.len() + 4)));
}

fn prf_row(label: &str, tp: usize, fp: usize, fn_: usize, n_cases: usize) {
    let (p, r, f) = f1(tp, fp, fn_);
    println!(
        "  {label:<32} P={p:.3}  R={r:.3}  F1={f:.3}  ({n_cases} cases, tp={tp} fp={fp} fn={fn_})"
    );
}

fn main() {
    // Build engines once — the resonance model construction is the expensive part.
    let regex_engine = Engine::new(
        PassConfig { regex: true, ner: false, identity: false, resonance: false },
        None,
        None,
    );
    // Model::from_env() uses the bundled ENGLISH_PROSE seed (PII_RESONANCE_PROSE not set).
    let resonance_model = resonance::Model::from_env();
    let resonance_engine = Engine::new(
        PassConfig { regex: false, ner: false, identity: false, resonance: true },
        None,
        None,
    );

    let cases = eval_cases();

    // ── Category A: Structured PII — regex+checksum pass ────────────────────────────────────
    header("REGEX + CHECKSUM PASS");

    let cat_a_pos: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_a") && !c.tags.contains(&"negative"))
        .collect();
    let cat_a_neg: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_a") && c.tags.contains(&"negative"))
        .collect();

    let (mut tp_a, mut fp_a, mut fn_a) = (0usize, 0usize, 0usize);
    for case in &cat_a_pos {
        let pred = findings(&regex_engine, &case.text);
        let (tp, fp, fn_) = score_exact(&case.expected, &pred);
        tp_a += tp; fp_a += fp; fn_a += fn_;
        if fn_ > 0 || fp > 0 {
            println!("  [A miss] {}", case.note);
            println!("    expected: {:?}", case.expected);
            println!("    got:      {pred:?}");
        }
    }
    prf_row("Structured PII (positives)", tp_a, fp_a, fn_a, cat_a_pos.len());

    let mut fp_a_neg = 0usize;
    for case in &cat_a_neg {
        let pred = findings(&regex_engine, &case.text);
        if !pred.is_empty() {
            fp_a_neg += pred.len();
            println!("  [A fp]   {} → {:?}", case.note, pred);
        }
    }
    println!("  {:<32} FP count: {fp_a_neg}  ({} probes)", "Structured PII (negatives)", cat_a_neg.len());

    // ── Category B: Credentials ──────────────────────────────────────────────────────────────

    let cat_b_pos: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_b") && !c.tags.contains(&"negative"))
        .collect();
    let cat_b_neg: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_b") && c.tags.contains(&"negative"))
        .collect();

    let (mut tp_b, mut fp_b, mut fn_b) = (0usize, 0usize, 0usize);
    for case in &cat_b_pos {
        let pred = findings(&regex_engine, &case.text);
        let (tp, fp, fn_) = score_exact(&case.expected, &pred);
        tp_b += tp; fp_b += fp; fn_b += fn_;
        if fn_ > 0 || fp > 0 {
            println!("  [B miss] {}", case.note);
            println!("    expected: {:?}", case.expected);
            println!("    got:      {pred:?}");
        }
    }
    prf_row("Credentials (positives)", tp_b, fp_b, fn_b, cat_b_pos.len());

    let mut fp_b_neg = 0usize;
    for case in &cat_b_neg {
        let pred = findings(&regex_engine, &case.text);
        if !pred.is_empty() {
            fp_b_neg += pred.len();
            println!("  [B fp]   {} → {:?}", case.note, pred);
        }
    }
    println!("  {:<32} FP count: {fp_b_neg}  ({} probes)", "Credentials (negatives)", cat_b_neg.len());

    // ── Combined regex pass row ────────────────────────────────────────────────────────────────

    let total_tp = tp_a + tp_b;
    let total_fp = fp_a + fp_b;
    let total_fn = fn_a + fn_b;
    prf_row("COMBINED regex pass", total_tp, total_fp, total_fn,
        cat_a_pos.len() + cat_b_pos.len());
    println!();
    println!("  Published ref: Presidio PIIBench F1=0.139 (cross-domain, 48 types)");
    println!("  Our target: F1 > 0.90 on known-format IDs");

    // ── Category C: Resonance pass ───────────────────────────────────────────────────────────
    header("RESONANCE PASS  [model: bundled ENGLISH_PROSE seed]");

    let cat_c_pos: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_c") && !c.tags.contains(&"negative"))
        .collect();
    let cat_c_neg: Vec<&EvalCase> = cases.iter()
        .filter(|c| c.tags.contains(&"cat_c") && c.tags.contains(&"negative"))
        .collect();

    // Resonance span boundaries aren't exact — use 80% overlap scoring for recall.
    let (mut tp_c, mut fp_c, mut fn_c) = (0usize, 0usize, 0usize);
    for case in &cat_c_pos {
        let pred = findings(&resonance_engine, &case.text);
        let (tp, fp, fn_) = score_overlap(&case.expected, &pred, 0.80);
        tp_c += tp; fp_c += fp; fn_c += fn_;
        if fn_ > 0 {
            println!("  [C miss] {}", case.note);
            println!("    expected: {:?}", case.expected);
            println!("    got:      {pred:?}");
        }
    }
    prf_row("Unknown secrets (≥80% overlap)", tp_c, fp_c, fn_c, cat_c_pos.len());

    println!();
    println!("  False-positive probes:");
    for case in &cat_c_neg {
        let pred: Vec<_> = resonance::scan_with(&resonance_model, &case.text);
        let status = if pred.is_empty() { "OK  " } else { "FP  " };
        let short_text: String = case.text.chars().take(60).collect();
        let ellipsis = if case.text.len() > 60 { "…" } else { "" };
        println!("    [{status}] {}: {:?}{ellipsis}", case.note.split(" — ").next().unwrap_or(case.note), short_text);
        if !pred.is_empty() {
            for (s, e, score) in &pred {
                println!("           span [{s},{e}) score={score:.3}: {:?}", &case.text[*s..*e]);
            }
        }
    }

    println!();
    println!("  Published ref: TruffleHog/Gitleaks — entropy threshold only, no published F1");
    println!("  GLiNER2-PII   SPY benchmark F1=0.471 (7 types, legal+medical docs)");

    // ── Summary ───────────────────────────────────────────────────────────────────────────────
    header("SUMMARY");
    let (p_ab, r_ab, f_ab) = f1(total_tp, total_fp, total_fn);
    let (p_c, r_c, f_c) = f1(tp_c, fp_c, fn_c);
    println!("  Regex pass  — P={p_ab:.3} R={r_ab:.3} F1={f_ab:.3}");
    println!("  Resonance   — P={p_c:.3}  R={r_c:.3}  F1={f_c:.3}  (≥80% overlap, small positive set)");
    println!("  Presidio    — F1=0.139 (PIIBench, 48 types, cross-domain)");
    println!("  GLiNER2-PII — F1=0.471 (SPY benchmark, 7 types)");
    println!();
    println!("Note: NER pass skipped (no model loaded in eval — run with PII_NER=1 and a model path).");
}

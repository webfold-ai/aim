//! Closed-form judge: exact-match + set-F1, no model calls.

use std::collections::HashSet;

/// Exact-match: predicted label set equals gold label set (order
/// independent, duplicates collapsed).
pub fn exact_match(predicted: &[String], gold: &[String]) -> bool {
    let p: HashSet<&str> = predicted.iter().map(String::as_str).collect();
    let g: HashSet<&str> = gold.iter().map(String::as_str).collect();
    p == g
}

/// Set precision / recall / F1 — softer than exact-match, useful when a
/// backend over- or under-predicts.
pub fn set_f1(predicted: &[String], gold: &[String]) -> (f64, f64, f64) {
    let p: HashSet<&str> = predicted.iter().map(String::as_str).collect();
    let g: HashSet<&str> = gold.iter().map(String::as_str).collect();
    if p.is_empty() && g.is_empty() {
        return (1.0, 1.0, 1.0);
    }
    if p.is_empty() || g.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let tp = p.intersection(&g).count() as f64;
    let precision = tp / p.len() as f64;
    let recall = tp / g.len() as f64;
    let f1 = if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    };
    (precision, recall, f1)
}

/// Project an integer `class` index onto a labels list using a
/// label vocabulary. If `vocab` is shorter than `class`, returns an empty
/// label set (predict "unknown").
pub fn class_to_labels(class: i64, vocab: &[&str]) -> Vec<String> {
    if class < 0 {
        return Vec::new();
    }
    vocab
        .get(class as usize)
        .map(|s| vec![(*s).to_string()])
        .unwrap_or_default()
}

/// Latency percentile from a sorted slice of microsecond samples.
pub fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_true_when_sets_equal() {
        let p = vec!["a".to_string(), "b".to_string()];
        let g = vec!["b".to_string(), "a".to_string()];
        assert!(exact_match(&p, &g));
    }

    #[test]
    fn exact_match_false_on_subset() {
        let p = vec!["a".to_string()];
        let g = vec!["a".to_string(), "b".to_string()];
        assert!(!exact_match(&p, &g));
    }

    #[test]
    fn f1_handles_empty_inputs() {
        let empty: Vec<String> = vec![];
        assert_eq!(set_f1(&empty, &empty), (1.0, 1.0, 1.0));
        let one = vec!["a".to_string()];
        assert_eq!(set_f1(&one, &empty), (0.0, 0.0, 0.0));
    }

    #[test]
    fn f1_perfect() {
        let v = vec!["a".to_string(), "b".to_string()];
        let (_, _, f1) = set_f1(&v, &v);
        assert!((f1 - 1.0).abs() < 1e-9);
    }
}

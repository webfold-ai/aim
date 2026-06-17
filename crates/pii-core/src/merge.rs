//! Internal span type + merge/apply — ported from the `pademelon-pii-worker`.

use std::borrow::Cow;

/// A detected span before it becomes a [`crate::Finding`]. `end` is exclusive; both are byte
/// offsets into the original text. `entity_type` is `'static` for regex hits and owned for NER
/// hits, hence `Cow`.
#[derive(Debug, Clone)]
pub struct Span {
    pub entity_type: Cow<'static, str>,
    pub start: usize,
    pub end: usize,
    pub score: f32,
}

impl Span {
    /// A span with a `'static` label (regex/checksum pass).
    #[must_use]
    pub fn at(entity_type: &'static str, start: usize, end: usize, score: f32) -> Self {
        Self {
            entity_type: Cow::Borrowed(entity_type),
            start,
            end,
            score,
        }
    }

    /// A span with an owned label (NER pass).
    #[must_use]
    pub fn owned(entity_type: String, start: usize, end: usize, score: f32) -> Self {
        Self {
            entity_type: Cow::Owned(entity_type),
            start,
            end,
            score,
        }
    }
}

/// Drop empty/out-of-range spans, then keep a non-overlapping set. On overlap the winner is, in
/// order: earlier start, then **higher score** (a checksum-validated hit beats a looser regex hit
/// at the same place — e.g. an AU Medicare number over a NANP-shaped phone match), then longer
/// span. Result is sorted by `start` and non-overlapping.
#[must_use]
pub fn merge_spans(mut spans: Vec<Span>, text_len: usize) -> Vec<Span> {
    spans.retain(|s| s.start < s.end && s.end <= text_len);
    spans.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then(b.score.total_cmp(&a.score))
            .then(b.end.cmp(&a.end))
    });
    let mut kept: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        if kept.last().is_none_or(|last| s.start >= last.end) {
            kept.push(s);
        }
    }
    kept
}

/// Build the redacted string: each span becomes `[ENTITY_TYPE]`. `spans` must be the
/// non-overlapping, start-sorted output of [`merge_spans`] (and the offsets must fall on UTF-8
/// char boundaries, which regex matches and located substrings do).
#[must_use]
pub fn apply(text: &str, spans: &[Span]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    for s in spans {
        if s.start < pos
            || s.end > text.len()
            || !text.is_char_boundary(s.start)
            || !text.is_char_boundary(s.end)
        {
            continue; // defensive — merge_spans already enforces this
        }
        out.push_str(&text[pos..s.start]);
        out.push('[');
        out.push_str(&s.entity_type);
        out.push(']');
        pos = s.end;
    }
    out.push_str(&text[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_span_wins_on_overlap() {
        let spans = vec![
            Span::at("SHORT", 0, 5, 0.6),
            Span::at("LONG", 0, 10, 1.0),
            Span::at("AFTER", 10, 15, 1.0),
        ];
        let merged = merge_spans(spans, 20);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].entity_type, "LONG");
        assert_eq!(merged[1].entity_type, "AFTER");
    }

    #[test]
    fn apply_replaces_with_labels() {
        let text = "a 1.2.3.4 b";
        let merged = merge_spans(vec![Span::at("IP_ADDRESS", 2, 9, 0.9)], text.len());
        assert_eq!(apply(text, &merged), "a [IP_ADDRESS] b");
    }

    #[test]
    fn out_of_range_spans_dropped() {
        let merged = merge_spans(
            vec![Span::at("X", 5, 5, 1.0), Span::at("Y", 3, 100, 1.0)],
            10,
        );
        assert!(merged.is_empty());
    }
}

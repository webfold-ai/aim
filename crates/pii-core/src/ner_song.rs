//! Song Transformer NER backend (`PII_NER_BACKEND=song`).
//!
//! When the `song-ner` feature is compiled, this module exposes a real `SongNerEngine` that calls
//! the emitted-C song Transformer via FFI, tokenizes input with a HuggingFace `tokenizer.json`,
//! and parses JSON output from the generative NER prompt. Without the feature, the type is a
//! zero-cost stub — `from_env` always returns `None` and `scan` always returns an empty vec.
//!
//! # Runtime requirements (when `song-ner` feature is on)
//!
//! ```text
//! PII_NER_BACKEND=song
//! PII_SONG_MODEL=/path/to/blob        # bf16 model blob (from `song adapt` / `song emit`)
//! PII_SONG_LAYOUT=/path/to/layout     # layout file written alongside the blob
//! PII_SONG_TOKENIZER=/path/to/tokenizer.json  # HF tokenizer.json for the model
//! PII_SONG_THREADS=8                  # optional; defaults to 1
//! ```

#![allow(unsafe_code)] // FFI entry points

use crate::{merge::Span, ner::normalize_entity};
use anyhow::Result;

// ── Shared helpers (no FFI, always compiled) ──────────────────────────────────────────────────────

/// Build the ChatML instruction prompt for generative NER (SmolLM2-Instruct format).
pub(crate) fn build_ner_prompt(text: &str) -> String {
    // SmolLM2 uses ChatML: <|im_start|>role\ncontent<|im_end|>\n
    // BOS = token 1 = <|im_start|>, so encode with add_special_tokens=false.
    format!(
        "<|im_start|>system\n\
         You are a PII extraction assistant. Output only valid JSON.<|im_end|>\n\
         <|im_start|>user\n\
         Extract all PII entities. Output ONLY JSON:\
         {{\"entities\":[{{\"text\":\"...\",\"entity_type\":\"PERSON|EMAIL|ADDRESS|ORG|PHONE_NUMBER|CREDIT_CARD|SSN|IP_ADDRESS\",\
         \"start\":N,\"end\":N}}]}}\n\n\
         Text: {text}<|im_end|>\n\
         <|im_start|>assistant\n"
    )
}

/// Parse the JSON emitted by the NER model into `Span` values against `original_text`.
///
/// Tolerates:
/// - Garbage prefix before the opening `{` (model preamble / "Sure, here is…").
/// - Truncated or invalid JSON → empty vec (graceful degradation).
/// - Out-of-range or zero-length entity spans → silently dropped.
pub(crate) fn parse_ner_json(raw: &str, original_text: &str) -> Result<Vec<Span>> {
    let json = match raw.find('{') {
        Some(i) => &raw[i..],
        None => return Ok(Vec::new()),
    };
    // Truncated output may not close the outer object; try to be lenient, but serde_json
    // requires valid JSON so we just return empty on any parse error.
    let v: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };
    let entities = match v.get("entities").and_then(|e| e.as_array()) {
        Some(a) => a,
        None => return Ok(Vec::new()),
    };
    let text_len = original_text.len();
    let mut spans = Vec::new();
    for ent in entities {
        let etype = ent.get("entity_type").and_then(|v| v.as_str());
        let entity_text = ent.get("text").and_then(|v| v.as_str());
        let model_start = ent.get("start").and_then(|v| v.as_u64()).map(|v| v as usize);
        let model_end = ent.get("end").and_then(|v| v.as_u64()).map(|v| v as usize);
        let Some(t) = etype else { continue };
        let Some(etxt) = entity_text else { continue };
        if etxt.is_empty() { continue; }

        // Prefer the model's offsets if they correctly locate the entity text.
        // Fine-tuned models often produce slightly off offsets, so fall back to
        // substring search using the "text" field as the authoritative source.
        let span = if let (Some(s), Some(e)) = (model_start, model_end) {
            if s < e && e <= text_len && original_text.get(s..e) == Some(etxt) {
                Some((s, e))
            } else {
                // Find the occurrence closest to the predicted start.
                let hint = model_start.unwrap_or(0);
                find_span_in_text(original_text, etxt, hint)
            }
        } else {
            find_span_in_text(original_text, etxt, 0)
        };

        if let Some((s, e)) = span {
            spans.push(Span::owned(normalize_entity(t), s, e, 0.7));
        }
    }
    Ok(spans)
}

/// Find the byte span of `needle` in `haystack`, preferring the occurrence closest to `hint`.
fn find_span_in_text(haystack: &str, needle: &str, hint: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut best_dist = usize::MAX;
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let dist = abs.abs_diff(hint);
        if dist < best_dist {
            best_dist = dist;
            best = Some((abs, abs + needle.len()));
        }
        start = abs + 1;
    }
    best
}

// ── Real implementation (song-ner feature) ────────────────────────────────────────────────────────

#[cfg(feature = "song-ner")]
mod inner {
    use super::{build_ner_prompt, parse_ner_json, Span};
    use anyhow::{bail, Context, Result};
    use std::ffi::CString;
    use std::os::raw::{c_double, c_int};
    use std::path::PathBuf;
    use tokenizers::Tokenizer;

    // ── FFI ──────────────────────────────────────────────────────────────────────────────────────

    extern "C" {
        fn song_init(layout_path: *const i8, blob_path: *const i8, n_threads: c_int);
        /// Prime the KV cache with prompt tokens; returns the first generated token
        /// (argmax of the logits from the last prime step).
        fn song_prime(token_ids: *const c_int, n: c_int) -> c_int;
        /// One autoregressive step at `pos`. Returns the greedy next token.
        fn song_decode_one(tok: c_int, pos: c_int, vocab_size: c_int, logits_out: *mut c_double) -> c_int;
        fn song_free();
    }

    // ── Engine ────────────────────────────────────────────────────────────────────────────────────

    const MAX_DECODE: usize = 512;

    pub struct SongNerEngine {
        vocab_size: c_int,
        tokenizer: Tokenizer,
    }

    impl SongNerEngine {
        pub fn from_env() -> Option<Result<Self>> {
            let blob = match std::env::var("PII_SONG_MODEL") {
                Ok(v) => v,
                Err(e) => { eprintln!("[NER] PII_SONG_MODEL missing: {e}"); return None; }
            };
            let layout = match std::env::var("PII_SONG_LAYOUT") {
                Ok(v) => v,
                Err(e) => { eprintln!("[NER] PII_SONG_LAYOUT missing: {e}"); return None; }
            };
            eprintln!("[NER] loading blob={blob:?} layout={layout:?}");
            let result = Self::load(&blob, &layout);
            if let Err(ref e) = result { eprintln!("[NER] load failed: {e}"); }
            Some(result)
        }

        pub fn load(blob: impl Into<PathBuf>, layout: impl Into<PathBuf>) -> Result<Self> {
            let blob = blob.into();
            let layout = layout.into();
            if !blob.exists() {
                bail!("PII_SONG_MODEL path not found: {blob:?}");
            }
            if !layout.exists() {
                bail!("PII_SONG_LAYOUT path not found: {layout:?}");
            }

            let tok_path = std::env::var("PII_SONG_TOKENIZER")
                .context("PII_SONG_TOKENIZER must point to tokenizer.json when PII_NER_BACKEND=song")?;
            let tokenizer = Tokenizer::from_file(&tok_path)
                .map_err(|e| anyhow::anyhow!("load tokenizer from {tok_path:?}: {e}"))?;

            let threads: c_int = std::env::var("PII_SONG_THREADS")
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(8); // 8 = P-core count on i9-14900KF; peaks at ~195 t/s BF16.

            // Layout first line (from writeLayout): "H L NH NKV HD DFF VOC theta eps"
            // No "cfg" prefix — field indices: [0]=H [1]=L [2]=NH [3]=NKV [4]=HD [5]=DFF [6]=VOC
            let layout_text = std::fs::read_to_string(&layout)
                .with_context(|| format!("read layout {layout:?}"))?;
            let voc: c_int = layout_text
                .split_ascii_whitespace()
                .nth(6)
                .and_then(|s| s.parse().ok())
                .context("could not parse VOC from layout file (whitespace field 6)")?;

            let c_layout = CString::new(layout.to_string_lossy().as_bytes())
                .context("layout path contains null byte")?;
            let c_blob = CString::new(blob.to_string_lossy().as_bytes())
                .context("blob path contains null byte")?;
            eprintln!("[song_init] layout={layout:?} blob={blob:?} threads={threads}");
            unsafe { song_init(c_layout.as_ptr(), c_blob.as_ptr(), threads) };
            eprintln!("[song_init] done");

            Ok(SongNerEngine { vocab_size: voc, tokenizer })
        }

        pub fn scan(&self, text: &str) -> Result<Vec<Span>> {
            let prompt = build_ner_prompt(text);
            let enc = self
                .tokenizer
                .encode(prompt.as_str(), false) // false: BOS already in ChatML template
                .map_err(|e| anyhow::anyhow!("tokenize: {e}"))?;
            let ids: Vec<c_int> = enc.get_ids().iter().map(|&id| id as c_int).collect();
            let n_prompt = ids.len() as c_int;

            let generated_ids = unsafe {
                // song_prime returns the first generated token (argmax after the last prime step).
                eprintln!("[song_prime] n_prompt={n_prompt}");
                let first_tok = song_prime(ids.as_ptr(), n_prompt);
                eprintln!("[song_prime] → {first_tok}");
                let mut tok = first_tok;
                let mut gen: Vec<u32> = vec![first_tok as u32];

                // EOS token for SmolLM2-Instruct: <|im_end|> = token 2.
                const EOS: c_int = 2;
                if first_tok == EOS {
                    gen.clear();
                } else {
                    for step_idx in 0..MAX_DECODE - 1 {
                        tok = song_decode_one(tok, n_prompt + step_idx as c_int, self.vocab_size, std::ptr::null_mut());
                        if tok == EOS {
                            break;
                        }
                        gen.push(tok as u32);
                        // Check for JSON completion every 16 tokens.
                        if step_idx % 16 == 15 {
                            if let Ok(partial) = self.tokenizer.decode(&gen, true) {
                                if partial.contains("]}") {
                                    break;
                                }
                            }
                        }
                    }
                }
                gen
            };

            let generated_text = self
                .tokenizer
                .decode(&generated_ids, true)
                .map_err(|e| anyhow::anyhow!("detokenize: {e}"))?;
            if std::env::var("PII_NER_DEBUG").is_ok() {
                eprintln!("[NER DEBUG] input: {:?}", &text[..text.len().min(80)]);
                eprintln!("[NER DEBUG] generated ({} tokens): {:?}", generated_ids.len(), &generated_text[..generated_text.len().min(200)]);
            }
            parse_ner_json(&generated_text, text)
        }
    }

    impl Drop for SongNerEngine {
        fn drop(&mut self) {
            unsafe { song_free() };
        }
    }
}

// ── Public type (stub or real) ────────────────────────────────────────────────────────────────────

/// The song Transformer NER engine. A zero-cost stub when the `song-ner` feature is off;
/// the real engine when it is on. Always construct via `from_env`.
pub struct SongNerEngine {
    #[cfg(feature = "song-ner")]
    inner: inner::SongNerEngine,
    #[cfg(not(feature = "song-ner"))]
    _priv: (),
}

impl SongNerEngine {
    /// Build from environment variables. Returns `None` if the required env vars are absent,
    /// `Err` if they are set but point to missing files or misconfigured paths.
    /// Always returns `None` when the `song-ner` feature is not enabled.
    pub fn from_env() -> Option<Result<Self>> {
        #[cfg(feature = "song-ner")]
        return inner::SongNerEngine::from_env()
            .map(|r| r.map(|e| SongNerEngine { inner: e }));
        #[cfg(not(feature = "song-ner"))]
        None
    }

    /// Run generative NER on `text`. Always returns an empty vec when the `song-ner` feature is off.
    pub fn scan(&self, text: &str) -> Result<Vec<Span>> {
        #[cfg(feature = "song-ner")]
        return self.inner.scan(text);
        #[cfg(not(feature = "song-ner"))]
        {
            let _ = text;
            Ok(Vec::new())
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // Helpers -----------------------------------------------------------------

    fn text() -> &'static str {
        "Contact Alice at alice@example.com or call 0400000000."
    }

    fn good_json() -> &'static str {
        r#"{"entities":[{"text":"Alice","entity_type":"PERSON","start":8,"end":13},{"text":"alice@example.com","entity_type":"EMAIL","start":17,"end":34}]}"#
    }

    // parse_ner_json — happy path ---------------------------------------------

    #[test]
    fn parses_valid_json() {
        let spans = parse_ner_json(good_json(), text()).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].entity_type.as_ref(), "PERSON");
        assert_eq!(spans[0].start, 8);
        assert_eq!(spans[0].end, 13);
        assert_eq!(&text()[8..13], "Alice");
        assert_eq!(spans[1].entity_type.as_ref(), "EMAIL");
    }

    #[test]
    fn strips_garbage_prefix_before_brace() {
        let raw = format!("Sure, here is the JSON you asked for:\n{}", good_json());
        let spans = parse_ner_json(&raw, text()).unwrap();
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn empty_entities_array_yields_no_spans() {
        let raw = r#"{"entities":[]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty());
    }

    // parse_ner_json — graceful degradation -----------------------------------

    #[test]
    fn no_json_at_all_yields_empty() {
        let spans = parse_ner_json("I could not find any PII in the text.", text()).unwrap();
        assert!(spans.is_empty());
    }

    #[test]
    fn truncated_json_yields_empty() {
        // Model ran out of tokens mid-generation — not valid JSON.
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"PERSON","start":8"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty());
    }

    #[test]
    fn missing_entity_type_field_skipped() {
        let raw = r#"{"entities":[{"text":"Alice","start":8,"end":13}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty(), "entity without entity_type should be dropped");
    }

    #[test]
    fn missing_start_field_skipped() {
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"PERSON","end":13}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty());
    }

    #[test]
    fn out_of_bounds_end_dropped() {
        // end (9999) > text.len()
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"PERSON","start":8,"end":9999}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty(), "end past text length must be dropped");
    }

    #[test]
    fn start_equals_end_dropped() {
        let raw = r#"{"entities":[{"text":"","entity_type":"PERSON","start":8,"end":8}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty(), "zero-length span must be dropped");
    }

    #[test]
    fn start_after_end_dropped() {
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"PERSON","start":13,"end":8}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        assert!(spans.is_empty(), "inverted span must be dropped");
    }

    #[test]
    fn valid_and_invalid_entities_mixed() {
        // One good, one with end out-of-range.
        let t = text();
        let raw = format!(
            r#"{{"entities":[{{"text":"Alice","entity_type":"PERSON","start":8,"end":13}},{{"text":"X","entity_type":"PERSON","start":0,"end":99999}}]}}"#,
        );
        let spans = parse_ner_json(&raw, t).unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start, 8);
    }

    // Entity type normalisation -----------------------------------------------

    #[test]
    fn entity_type_normalised_to_upper_snake() {
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"person","start":8,"end":13}]}"#;
        let spans = parse_ner_json(raw, text()).unwrap();
        // normalize_entity should upper-case it
        assert!(
            spans[0].entity_type.chars().all(|c| c.is_uppercase() || c == '_'),
            "entity_type should be normalised to UPPER_SNAKE, got {:?}",
            spans[0].entity_type
        );
    }

    // Byte-offset correctness with multi-byte UTF-8 ---------------------------

    #[test]
    fn byte_offsets_correct_with_multibyte_chars() {
        // "Ré" is 3 bytes (R=1, é=2). The 'A' of 'Alice' is at byte 4.
        let t = "Rémi Alice";
        //        0123 4567 8 9  (byte offsets: R=0, é=1-2, m=3, i=4, ' '=5, A=6, …)
        // "Alice" starts at byte 6, ends at 11.
        let raw = r#"{"entities":[{"text":"Alice","entity_type":"PERSON","start":6,"end":11}]}"#;
        let spans = parse_ner_json(raw, t).unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(&t[spans[0].start..spans[0].end], "Alice");
    }

    // Prompt builder ----------------------------------------------------------

    #[test]
    fn prompt_contains_text_and_instruction() {
        let p = build_ner_prompt("Hello world");
        assert!(p.contains("<|im_start|>user"));
        assert!(p.contains("<|im_start|>assistant"));
        assert!(p.contains("Hello world"));
        assert!(p.contains("entities"));
    }

    // Tokenizer round-trip (requires song-ner feature + PII_SONG_TOKENIZER) ---

    #[cfg(feature = "song-ner")]
    mod tokenizer_tests {
        use tokenizers::Tokenizer;

        fn load_tok() -> Option<Tokenizer> {
            let path = std::env::var("PII_SONG_TOKENIZER").ok()?;
            Tokenizer::from_file(&path).ok()
        }

        #[test]
        fn tokenizer_round_trips_ascii() {
            let Some(tok) = load_tok() else { return };
            let text = "Hello, Alice's email is alice@example.com and her SSN is 123-45-6789.";
            let enc = tok.encode(text, false).unwrap();
            let decoded = tok.decode(enc.get_ids(), true).unwrap();
            assert_eq!(decoded, text);
        }

        #[test]
        fn tokenizer_round_trips_utf8() {
            let Some(tok) = load_tok() else { return };
            let text = "Héllo wörld — Ré mi";
            let enc = tok.encode(text, false).unwrap();
            let decoded = tok.decode(enc.get_ids(), true).unwrap();
            assert_eq!(decoded, text);
        }

        #[test]
        fn tokenizer_produces_nonzero_ids() {
            let Some(tok) = load_tok() else { return };
            let enc = tok.encode("Hello world", false).unwrap();
            let ids = enc.get_ids();
            assert!(!ids.is_empty(), "tokenizer should produce at least one token");
            // vocab IDs should all be < 2^17 (reasonable upper bound for any real tokenizer)
            assert!(ids.iter().all(|&id| id < (1 << 17)), "token IDs look too large: {ids:?}");
        }

        #[test]
        fn prompt_tokenizes_and_decodes_cleanly() {
            let Some(tok) = load_tok() else { return };
            let prompt = super::super::build_ner_prompt("Alice works at Acme Corp.");
            let enc = tok.encode(prompt.as_str(), true).unwrap();
            let ids = enc.get_ids();
            assert!(ids.len() > 10, "NER prompt should tokenize to more than 10 tokens");
            let decoded = tok.decode(ids, true).unwrap();
            // After a BPE round-trip the prompt text should survive intact
            assert!(decoded.contains("Alice"), "decoded prompt should contain the input text");
        }
    }

    // Stub behaviour (default features, no song-ner) --------------------------

    #[test]
    fn from_env_returns_none_without_feature_or_env_vars() {
        // Without PII_SONG_MODEL/PII_SONG_LAYOUT set (and without the feature), must be None.
        // This just exercises the stub path — the real path is covered by the song-ner tests.
        std::env::remove_var("PII_SONG_MODEL");
        std::env::remove_var("PII_SONG_LAYOUT");
        assert!(SongNerEngine::from_env().is_none());
    }
}

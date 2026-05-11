//! `pii-core` — the detection/redaction engine behind `pii-svc`.
//!
//! Implements the same contract as the `pademelon-pii-worker` (Cloudflare) so this can be a
//! drop-in self-hosted backend: given `text`, return `redacted_text` (each detected span replaced
//! by `[ENTITY_TYPE]`) plus `findings` with byte offsets into the *original* text.
//!
//! Two detection passes, then [`merge::merge_spans`] (overlaps → longer span wins):
//!  1. **Deterministic regex + checksum** ([`regex_pass`]) — `EMAIL_ADDRESS`, `IP_ADDRESS`,
//!     `PHONE_NUMBER` (AU), `CREDIT_CARD` (Luhn), `AU_TFN` (weighted mod-11), `AU_ABN`
//!     (subtract-1 then weighted mod-89), `AU_MEDICARE` (weighted mod-10). score `1.0` (IPs `0.9`).
//!  2. **Contextual NER** ([`ner`]) — a GLiNER-PII ONNX model via `gline-rs` (PERSON, ADDRESS,
//!     ORGANIZATION, `DATE_OF_BIRTH`, …). score ≈ `0.6`. Env-gated and fail-soft: if the model can't
//!     be loaded the service keeps running on the regex/checksum pass alone.
//!
//! The catch-all entry point is [`redact`].

pub mod merge;
pub mod ner;
pub mod regex_pass;
pub mod types;

pub use merge::{apply, merge_spans, Span};
pub use ner::{NerConfig, NerEngine};
pub use types::{Finding, RedactRequest, RedactResponse};

/// Which passes to run. Built from the process environment by [`Engine::from_env`].
#[derive(Debug, Clone, Copy)]
pub struct PassConfig {
    /// Run the deterministic regex+checksum pass. Default `true`.
    pub regex: bool,
    /// Run the contextual NER pass (if an engine is loaded). Default `true`.
    pub ner: bool,
}

impl Default for PassConfig {
    fn default() -> Self {
        Self {
            regex: true,
            ner: true,
        }
    }
}

/// The redaction engine: pass config + an optional (lazily/up-front loaded) NER engine.
///
/// Construct with [`Engine::from_env`] at startup; share it (`Arc<Engine>`) across requests —
/// the NER engine holds an ONNX session and is cheap to `predict` against but not to build.
pub struct Engine {
    passes: PassConfig,
    ner: Option<NerEngine>,
}

impl Engine {
    /// Build from `PassConfig` + an already-loaded NER engine (or `None`).
    #[must_use]
    pub fn new(passes: PassConfig, ner: Option<NerEngine>) -> Self {
        Self { passes, ner }
    }

    /// Read `PII_REGEX` (default `true`) and `PII_NER` (default `true`); if the NER pass is on,
    /// try to load the GLiNER-PII model per [`NerConfig::from_env`]. A load failure is logged
    /// and degraded to "regex only" — it never errors out of here.
    #[must_use]
    pub fn from_env() -> Self {
        let passes = PassConfig {
            regex: env_flag("PII_REGEX", true),
            ner: env_flag("PII_NER", true),
        };
        let ner = if passes.ner {
            match NerEngine::load(&NerConfig::from_env()) {
                Ok(e) => {
                    tracing::info!("PII NER pass enabled (GLiNER model loaded)");
                    Some(e)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "PII NER pass disabled — model failed to load; continuing with regex+checksum only");
                    None
                }
            }
        } else {
            tracing::info!("PII NER pass disabled by PII_NER");
            None
        };
        Self { passes, ner }
    }

    /// `true` if the contextual NER pass is active (configured on *and* a model is loaded).
    #[must_use]
    pub fn ner_active(&self) -> bool {
        self.passes.ner && self.ner.is_some()
    }

    /// Run the configured passes over `text`, merge, and produce the redacted string + findings.
    /// Never errors: a NER prediction hiccup is logged and we fall back to whatever regex found.
    #[must_use]
    pub fn redact(&self, text: &str) -> RedactResponse {
        if text.is_empty() {
            return RedactResponse {
                redacted_text: String::new(),
                findings: Vec::new(),
            };
        }
        let mut spans: Vec<Span> = Vec::new();
        if self.passes.regex {
            spans.extend(regex_pass::scan(text));
        }
        if self.passes.ner {
            if let Some(ner) = &self.ner {
                match ner.scan(text) {
                    Ok(mut s) => spans.append(&mut s),
                    Err(e) => {
                        tracing::warn!(error = %e, "NER pass failed; continuing with regex findings");
                    }
                }
            }
        }
        let merged = merge_spans(spans, text.len());
        let redacted_text = apply(text, &merged);
        let findings = merged
            .into_iter()
            .map(|s| Finding {
                entity_type: s.entity_type.into_owned(),
                start: s.start,
                end: s.end,
                score: s.score,
            })
            .collect();
        RedactResponse {
            redacted_text,
            findings,
        }
    }
}

/// One-shot convenience: build an [`Engine::from_env`] and [`Engine::redact`]. Builds the engine
/// (and may load the model) every call — fine for tests/CLI, not for a server hot path.
#[must_use]
pub fn redact(text: &str) -> RedactResponse {
    Engine::from_env().redact(text)
}

/// `true`/`false`/`1`/`0`/`yes`/`no` (case-insensitive) from env var `key`, else `default`.
pub(crate) fn env_flag(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

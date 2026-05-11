//! Pass 2 — contextual NER via a GLiNER-PII ONNX model, through the `gline-rs` engine
//! (crate `gline-rs`; the library is imported as `gliner`).
//!
//! `GLiNER` is a zero-shot NER model: you give it the text plus a list of entity *labels* to look
//! for and it returns spans. We feed it a fixed PII label set (PERSON, ADDRESS, ORGANIZATION,
//! `DATE_OF_BIRTH`, …) — the contextual things regex/checksum can't catch — and score the hits at
//! ~0.6 so the deterministic pass wins on overlap.
//!
//! API CAVEAT — `gline-rs` is young and its public surface has moved across releases. As of
//! v1.x the shape is, roughly:
//!
//! ```ignore
//! use orp::params::RuntimeParameters;
//! use gliner::model::{GLiNER, input::text::TextInput, params::Parameters};
//! use gliner::model::pipeline::token::TokenMode;        // or pipeline::span::SpanMode
//! let m = GLiNER::<TokenMode>::new(Parameters::default(), RuntimeParameters::default(),
//!                                  "tokenizer.json", "model.onnx")?;
//! let out = m.inference(TextInput::from_str(&[text], &labels)?)?;
//! for spans in out.spans { for s in spans { /* s.text(), s.class(), s.probability(), s.offsets() */ } }
//! ```
//!
//! If a bump breaks compilation, the call sites to revisit are [`NerEngine::load`] and
//! [`NerEngine::scan`] (everything `gline-rs`-specific is in this module, behind the `ner`
//! feature). The whole pass is also env-gated (`PII_NER`) and fail-soft — see [`crate::Engine`].
//!
//! Build without the `ner` feature for a regex/checksum-only crate (no ONNX runtime, no model
//! download): `cargo build -p pii-core --no-default-features`.

use crate::merge::Span;

/// PII entity labels to ask `GLiNER` for. Lower-cased natural-language labels work best with `GLiNER`;
/// the matching upper-snake-case `entity_type` emitted in findings is in [`normalize_entity`].
/// Deliberately *excludes* the things the regex/checksum pass already nails (email, phone, IP,
/// credit card, TFN, ABN, Medicare) to avoid double-detecting them with a weaker score.
pub const DEFAULT_LABELS: &[&str] = &[
    "person name",
    "street address",
    "organization",
    "date of birth",
    "passport number",
    "driver licence number",
    "bank account number",
    "username",
    "password",
];

/// Default GLiNER-PII model on the Hugging Face Hub. Apache-2.0, ~60 PII categories, CPU-friendly.
/// Alternative: `urchade/gliner_multi_pii-v1`.
pub const DEFAULT_MODEL_ID: &str = "knowledgator/gliner-pii-base-v1.0";

/// Where/what to load.
#[derive(Debug, Clone)]
pub struct NerConfig {
    /// Hugging Face model repo id (downloaded on first run to the HF cache, or pre-mounted).
    pub model_id: String,
    /// Entity labels to detect.
    pub labels: Vec<String>,
    /// Confidence assigned to NER hits in the merged output.
    pub score: f32,
}

impl Default for NerConfig {
    fn default() -> Self {
        Self {
            model_id: DEFAULT_MODEL_ID.to_owned(),
            labels: DEFAULT_LABELS.iter().map(|s| (*s).to_owned()).collect(),
            score: 0.6,
        }
    }
}

impl NerConfig {
    /// `PII_MODEL_ID` overrides the model repo; `PII_LABELS` (comma-separated) overrides the
    /// label set. `HF_TOKEN` (read by `hf-hub`/`gline-rs`) gates private/rate-limited downloads.
    #[must_use]
    pub fn from_env() -> Self {
        let mut c = Self::default();
        if let Ok(m) = std::env::var("PII_MODEL_ID") {
            let m = m.trim();
            if !m.is_empty() {
                m.clone_into(&mut c.model_id);
            }
        }
        if let Ok(l) = std::env::var("PII_LABELS") {
            let labels: Vec<String> = l
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            if !labels.is_empty() {
                c.labels = labels;
            }
        }
        c
    }
}

/// Map a `GLiNER` label (or class string) onto the upper-snake-case `entity_type` the contract uses.
#[must_use]
pub fn normalize_entity(label: &str) -> String {
    match label.trim().to_ascii_lowercase().as_str() {
        "person name" | "person" | "name" | "full name" => "PERSON".to_owned(),
        "street address" | "address" | "location" | "postal address" => "ADDRESS".to_owned(),
        "organization" | "organisation" | "org" | "company" => "ORGANIZATION".to_owned(),
        "date of birth" | "dob" | "birthdate" | "birth date" => "DATE_OF_BIRTH".to_owned(),
        "passport number" | "passport" => "PASSPORT_NUMBER".to_owned(),
        "driver licence number"
        | "driver license number"
        | "driver licence"
        | "drivers licence" => "DRIVER_LICENCE".to_owned(),
        "bank account number" | "bank account" | "iban" | "bsb" => "BANK_ACCOUNT".to_owned(),
        "username" | "user name" | "handle" => "USERNAME".to_owned(),
        "password" | "passphrase" => "PASSWORD".to_owned(),
        other => other.to_ascii_uppercase().replace([' ', '-'], "_"),
    }
}

// ── with the `ner` feature: the real gline-rs-backed engine ─────────────────────────────────

#[cfg(feature = "ner")]
mod backend {
    use super::{normalize_entity, NerConfig, Span};
    use anyhow::{Context, Result};

    // gline-rs is exported as the `gliner` crate.
    use gliner::model::pipeline::token::TokenMode;
    use gliner::model::{input::text::TextInput, params::Parameters, GLiNER};
    use orp::params::RuntimeParameters;

    /// A loaded `GLiNER` model + the configured label set. Holds an ONNX session; build once at
    /// startup and share (`Arc`) — `inference` is the cheap part, `new` is not.
    pub struct NerEngine {
        model: GLiNER<TokenMode>,
        labels: Vec<String>,
        score: f32,
    }

    impl NerEngine {
        /// Resolve `tokenizer.json` + `model.onnx` for `cfg.model_id` from the Hugging Face Hub
        /// (cache dir / `HF_HOME` / `HF_TOKEN` per the `hf-hub` defaults), then build the `GLiNER`
        /// model. Returns an error if download or model construction fails — the caller
        /// ([`crate::Engine::from_env`]) logs it and degrades to regex-only.
        pub fn load(cfg: &NerConfig) -> Result<Self> {
            let api = hf_hub::api::sync::Api::new().context("init hf-hub API")?;
            let repo = api.model(cfg.model_id.clone());
            let tokenizer = repo
                .get("tokenizer.json")
                .with_context(|| format!("fetch tokenizer.json for {}", cfg.model_id))?;
            // GLiNER ONNX weights are conventionally at onnx/model.onnx, sometimes model.onnx.
            let model_path = repo
                .get("onnx/model.onnx")
                .or_else(|_| repo.get("model.onnx"))
                .with_context(|| format!("fetch ONNX weights for {}", cfg.model_id))?;
            let model = GLiNER::<TokenMode>::new(
                Parameters::default(),
                RuntimeParameters::default(),
                tokenizer.to_str().context("tokenizer path not UTF-8")?,
                model_path.to_str().context("model path not UTF-8")?,
            )
            // gline-rs returns `Box<dyn Error + Send + Sync>`, which doesn't impl `Error` — so
            // `anyhow::Context` doesn't apply; map it to an `anyhow::Error` carrying the message.
            .map_err(|e| anyhow::anyhow!("construct GLiNER model: {e}"))?;
            Ok(Self {
                model,
                labels: cfg.labels.clone(),
                score: cfg.score,
            })
        }

        /// Run inference over `text` and return one [`Span`] per detected entity, located by its
        /// text in the original string (byte offsets). We re-locate rather than trust the model's
        /// own offsets, since `GLiNER` works over a tokenised/whitespace-normalised view of the text
        /// — `Span::offsets()` is available if you'd rather use it after validating the mapping.
        pub fn scan(&self, text: &str) -> Result<Vec<Span>> {
            if text.is_empty() || self.labels.is_empty() {
                return Ok(Vec::new());
            }
            let label_refs: Vec<&str> = self.labels.iter().map(String::as_str).collect();
            // gline-rs's `Result` is over `Box<dyn Error + Send + Sync>` (no `Error` impl) — map to anyhow.
            let input = TextInput::from_str(&[text], &label_refs)
                .map_err(|e| anyhow::anyhow!("build GLiNER input: {e}"))?;
            let output = self
                .model
                .inference(input)
                .map_err(|e| anyhow::anyhow!("GLiNER inference: {e}"))?;
            let mut out = Vec::new();
            for spans in output.spans {
                for span in spans {
                    let value = span.text().trim();
                    if value.is_empty() || value.len() > text.len() {
                        continue;
                    }
                    let entity_type = normalize_entity(span.class());
                    let mut from = 0usize;
                    while let Some(rel) = text[from..].find(value) {
                        let start = from + rel;
                        let end = start + value.len();
                        out.push(Span::owned(entity_type.clone(), start, end, self.score));
                        from = end;
                    }
                }
            }
            Ok(out)
        }
    }
}

#[cfg(feature = "ner")]
pub use backend::NerEngine;

// ── without the `ner` feature: a stub so the rest of the crate compiles unchanged ───────────

#[cfg(not(feature = "ner"))]
use anyhow::Result;

/// Stub engine for `--no-default-features` builds (no `gline-rs`, no ONNX). [`NerEngine::load`]
/// always errors; [`crate::Engine`] then runs regex/checksum only.
#[cfg(not(feature = "ner"))]
pub struct NerEngine {
    _private: (),
}

#[cfg(not(feature = "ner"))]
impl NerEngine {
    /// Always `Err` — this build was compiled without the `ner` feature.
    pub fn load(_cfg: &NerConfig) -> Result<Self> {
        anyhow::bail!("pii-core built without the `ner` feature — contextual NER pass unavailable")
    }

    /// Never called (load always fails) — returns empty.
    pub fn scan(&self, _text: &str) -> Result<Vec<Span>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_normalisation() {
        assert_eq!(normalize_entity("person name"), "PERSON");
        assert_eq!(normalize_entity("Organisation"), "ORGANIZATION");
        assert_eq!(normalize_entity("date of birth"), "DATE_OF_BIRTH");
        assert_eq!(normalize_entity("medicare card"), "MEDICARE_CARD");
    }

    #[test]
    fn config_from_env_defaults() {
        let c = NerConfig::default();
        assert_eq!(c.model_id, DEFAULT_MODEL_ID);
        assert!(!c.labels.is_empty());
        assert!((c.score - 0.6).abs() < f32::EPSILON);
    }
}

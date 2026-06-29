//! `pii-core` — the detection/redaction engine behind `pii-svc`.
//!
//! Implements the same contract as the `pademelon-pii-worker` (Cloudflare) so this can be a
//! drop-in self-hosted backend: given `text`, return `redacted_text` (each detected span replaced
//! by `[ENTITY_TYPE]`) plus `findings` with byte offsets into the *original* text.
//!
//! Detection passes, then [`merge::merge_spans`] (overlaps → longer span wins):
//!  1. **The deterministic sweep** ([`detect`]) — ONE web pass over every recognizer: email, IP
//!     (v4/v6), phone (AU/US/E.164), credit card (Luhn), AU TFN/ABN/Medicare, the credentials
//!     (`PRIVATE_KEY` PEM, `API_KEY` provider prefixes, `JWT`, `SECRET` credential assignments), and
//!     ~30 international identifiers — each format-anchored and checksum/structure-validated. score
//!     `1.0` (IPs `0.9`, structure-only `0.6`–`0.9`). The per-domain checksums live in [`intl`] and
//!     [`regex_pass`]; the sweep is the one structure that dispatches them.
//!  2. **Identity denylist** ([`identity`]) — operator-supplied literal names/handles
//!     (`PII_IDENTITY_FILE` / `PII_IDENTITY_TERMS`) → `PERSON`/`USERNAME`/`HOST`. score `1.0`.
//!     Empty by default (the service stays generic).
//!  3. **Contextual NER** ([`ner`]) — a GLiNER-PII ONNX model via `gline-rs` (PERSON, ADDRESS,
//!     ORGANIZATION, `DATE_OF_BIRTH`, …). score ≈ `0.6`. Env-gated and fail-soft: if the model can't
//!     be loaded the service keeps running on the deterministic sweep alone.
//!
//! The catch-all entry point is [`redact`].

pub mod detect;
pub mod eval;
pub mod hash;
pub mod identity;
pub mod intl;
pub mod merge;
pub mod ner;
pub mod ner_song;
pub mod regex_pass;
pub mod resonance;
pub mod tmatch;
pub mod types;

pub use identity::IdentityList;
pub use merge::{apply, merge_spans, Span};
pub use ner::{NerConfig, NerEngine};
pub use ner_song::SongNerEngine;
pub use types::{Finding, RedactRequest, RedactResponse};

/// Which passes to run. Built from the process environment by [`Engine::from_env`].
#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // a config of independent pass on/off flags
pub struct PassConfig {
    /// Run the deterministic regex+checksum pass. Default `true`.
    pub regex: bool,
    /// Run the contextual NER pass (if an engine is loaded). Default `true`.
    pub ner: bool,
    /// Run the deterministic identity-denylist pass (if a list is loaded). Default `true`.
    pub identity: bool,
    /// Run the streaming **resonance** pass — the suffix-filtration GET ([`resonance`]) that finds
    /// high-entropy secrets with no pattern list (alien-robust, catches unknown providers' keys).
    /// Default `false`: it over-emits on any random token, so it is opt-in (`PII_RESONANCE`).
    pub resonance: bool,
}

impl Default for PassConfig {
    fn default() -> Self {
        Self {
            regex: true,
            ner: true,
            identity: true,
            resonance: false,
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
    /// Song Transformer NER backend (`PII_NER_BACKEND=song`). When set, takes over the NER pass
    /// from `ner`; the two are mutually exclusive (song backend wins if both env vars are set).
    ner_song: Option<SongNerEngine>,
    identity: Option<IdentityList>,
    resonance: Option<resonance::Model>,
}

impl Engine {
    /// Build from `PassConfig` + an already-loaded NER engine (or `None`) + identity denylist.
    /// The resonance prose model is certified once here (the streaming law) iff `passes.resonance`.
    #[must_use]
    pub fn new(passes: PassConfig, ner: Option<NerEngine>, identity: Option<IdentityList>) -> Self {
        let resonance = passes.resonance.then(resonance::Model::from_env);
        Self {
            passes,
            ner,
            ner_song: None,
            identity,
            resonance,
        }
    }

    /// Read `PII_REGEX` (default `true`) and `PII_NER` (default `true`); if the NER pass is on,
    /// try to load the GLiNER-PII model per [`NerConfig::from_env`]. A load failure is logged
    /// and degraded to "regex only" — it never errors out of here.
    #[must_use]
    pub fn from_env() -> Self {
        let passes = PassConfig {
            regex: env_flag("PII_REGEX", true),
            ner: env_flag("PII_NER", true),
            identity: env_flag("PII_IDENTITY", true),
            resonance: env_flag("PII_RESONANCE", false),
        };
        let resonance = if passes.resonance {
            tracing::info!("PII resonance pass enabled (suffix-filtration secret detection)");
            Some(resonance::Model::from_env())
        } else {
            None
        };
        let identity = if passes.identity {
            if let Some(l) = IdentityList::from_env() {
                tracing::info!(
                    groups = l.group_count(),
                    "PII identity-denylist pass enabled"
                );
                Some(l)
            } else {
                tracing::info!("PII identity-denylist pass idle — no terms configured (PII_IDENTITY_FILE / PII_IDENTITY_TERMS)");
                None
            }
        } else {
            None
        };
        // PII_NER_BACKEND=song|gliner (default: gliner). When set to "song", the song Transformer
        // backend takes over the NER pass; GLiNER is not loaded.
        let ner_backend = std::env::var("PII_NER_BACKEND")
            .ok()
            .map(|v| v.trim().to_ascii_lowercase());
        let use_song_ner = ner_backend.as_deref() == Some("song");

        let ner_song = if passes.ner && use_song_ner {
            match SongNerEngine::from_env() {
                Some(Ok(e)) => {
                    tracing::info!("PII NER pass enabled (song Transformer backend)");
                    Some(e)
                }
                Some(Err(e)) => {
                    tracing::warn!(error = %e, "PII NER pass disabled — song backend failed to load; continuing with regex+checksum only");
                    None
                }
                None => {
                    tracing::info!("PII NER pass idle — PII_NER_BACKEND=song but PII_SONG_MODEL/PII_SONG_LAYOUT not set");
                    None
                }
            }
        } else {
            None
        };

        let ner = if passes.ner && !use_song_ner {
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
            if !use_song_ner {
                tracing::info!("PII NER pass disabled by PII_NER");
            }
            None
        };
        Self {
            passes,
            ner,
            ner_song,
            identity,
            resonance,
        }
    }

    /// `true` if the contextual NER pass is active (configured on *and* a model is loaded).
    #[must_use]
    pub fn ner_active(&self) -> bool {
        self.passes.ner && self.ner.is_some()
    }

    /// `true` if the song Transformer NER backend is loaded and active.
    #[must_use]
    pub fn ner_song_active(&self) -> bool {
        self.passes.ner && self.ner_song.is_some()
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
            // one web sweep over every deterministic recognizer (email/IP/phone/card/AU-ID,
            // credentials, international IDs) — the prose touched once, not once per family.
            spans.extend(detect::scan(text));
        }
        if self.passes.identity {
            if let Some(idl) = &self.identity {
                spans.extend(idl.scan(text));
            }
        }
        if let Some(model) = &self.resonance {
            // the suffix-filtration GET: high-entropy spans the patterns miss (unknown secrets).
            spans.extend(
                resonance::scan_with(model, text)
                    .into_iter()
                    .map(|(s, e, score)| Span::at("SECRET", s, e, score)),
            );
        }
        if self.passes.ner {
            if let Some(ner) = &self.ner_song {
                match ner.scan(text) {
                    Ok(mut s) => spans.append(&mut s),
                    Err(e) => {
                        tracing::warn!(error = %e, "song NER pass failed; continuing with regex findings");
                    }
                }
            } else if let Some(ner) = &self.ner {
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

#[cfg(test)]
mod resonance_pass_tests {
    use super::*;

    /// The resonance pass catches a high-entropy secret with an **unknown** prefix — one the regex
    /// provider list cannot match — demonstrating the alien-robust suffix-filtration GET, wired in.
    #[test]
    fn resonance_catches_unknown_prefix_secret() {
        let cfg = PassConfig {
            regex: true,
            ner: false,
            identity: false,
            resonance: true,
        };
        let unknown_key = "zztok-9Qf2KpW7xN4mB1vR8cL3yH6dG0aJ5sT"; // no provider prefix in secrets.rs
                                                                   // verbatim prose lead-in/-out (windows the bundled model has seen) around the unknown key
        let text = format!(
            "the operator recorded the following information for the file {unknown_key} before the change was applied"
        );

        // regex alone (no resonance) misses it — no known provider prefix
        let regex_only = Engine::new(
            PassConfig {
                resonance: false,
                ..cfg
            },
            None,
            None,
        );
        assert!(
            regex_only.redact(&text).findings.is_empty(),
            "the regex provider list should not match an unknown-prefix key"
        );

        // with the resonance pass on, the high-entropy span is found
        let with_res = Engine::new(cfg, None, None);
        let hits = with_res.redact(&text).findings;
        assert!(
            hits.iter()
                .any(|f| f.entity_type == "SECRET" && text[f.start..f.end].contains("9Qf2KpW7xN")),
            "resonance should flag the unknown high-entropy secret, got {hits:?}"
        );
    }
}

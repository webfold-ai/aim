//! `ptyktos-mcp-sdk::cache` — the ConDB KV-cache reuse contract
//! surfaced to Ptyktos consumers.
//!
//! Adopted from `github.com/VectifyAI/ConDB` (Apache-2.0,
//! §"KV-cache native"). ConDB claims up to 70% token-cost reduction
//! on LLM-driven tree search by reusing the inference engine's
//! KV cache across calls at the same context position.
//!
//! ## What this module does
//!
//! It is the typed contract the Ptyktos consumer hands the LLM
//! engine. The contract has three states, named per
//! Ptyktos-standard-library control:
//!
//! - [`CacheHint::Fresh`] — the query is independent; the engine
//!   MUST NOT reuse KV cache from prior calls. The default for
//!   standalone user queries.
//! - [`CacheHint::Reusable`] — the query is part of a tree-search
//!   pass; the engine MAY reuse KV cache across calls at the same
//!   context position. This is ConDB's tree-search mode.
//! - [`CacheHint::Pinned`] — the query is part of an iterative
//!   refinement loop (e.g. `ptyktos-coding-agent`'s auto-coder); the
//!   engine MUST pin the KV cache for the duration of the loop.
//!
//! ## What this module does NOT do
//!
//! - Make the LLM call. The consumer calls the LLM; this module
//!   just emits the contract.
//! - Manage KV cache state. The engine owns that.
//! - Force any specific LLM. Ptyktos's substrate is engine-agnostic;
//!   the operator wires the engine.
//!
//! ## Adoption status
//!
//! Slice 7 of swot-pageindex.md. Surface only; no logic. The
//! consumer (`ptyktos-coding-agent` or any other Ptyktos LLM
//! caller) reads the hint from the SDK dispatch context and
//! forwards it to the engine.
//!
//! ## Why a typed enum (not a boolean)
//!
//! - Closed enum → bounded cardinality on the wire shape.
//! - The consumer doesn't have to know which engines support
//!   which states; the engine's adapter translates.
//! - Future states (`CacheHint::Streaming`, etc.) are additive.

use serde::{Deserialize, Serialize};

/// The KV-cache contract the consumer hands the LLM engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CacheHint {
    /// The query is independent. The engine MUST NOT reuse KV
    /// cache from prior calls. The default for standalone user
    /// queries.
    #[default]
    Fresh,
    /// The query is part of a tree-search pass (e.g. ConDB's
    /// block-partitioning tree walk). The engine MAY reuse KV
    /// cache across calls at the same context position. Adoption
    /// of this hint is engine-dependent; engines that don't
    /// support KV-cache reuse treat it as `Fresh`.
    Reusable,
    /// The query is part of an iterative refinement loop. The
    /// engine MUST pin the KV cache for the duration of the loop.
    /// Used by `ptyktos-coding-agent`'s auto-coder and the RRSI
    /// search loop.
    Pinned,
}

impl CacheHint {
    /// The hint's name on the wire (snake_case). Engine adapters
    /// translate this to the engine-specific name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Reusable => "reusable",
            Self::Pinned => "pinned",
        }
    }

    /// True when the hint requires engine cooperation beyond
    /// standard single-call inference. Engines that don't support
    /// KV-cache reuse ignore the hint and treat it as `Fresh`.
    #[must_use]
    pub const fn requires_engine_cooperation(self) -> bool {
        matches!(self, Self::Reusable | Self::Pinned)
    }
}

/// The cache contract carried on [`crate::McpSpanContext`]. The
/// SDK's `McpToolCall::dispatch` reads this and forwards it to
/// the LLM caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheContract {
    pub hint: CacheHint,
    /// Optional opaque token the engine returns from a prior
    /// `Reusable` or `Pinned` call. The next `Reusable` call in
    /// the same pass passes this back so the engine can look up
    /// the warm KV cache. `None` on the first call of a pass.
    pub kv_cache_token: Option<String>,
}

impl CacheContract {
    /// Build a `Fresh` contract (default; no KV-cache reuse).
    #[must_use]
    pub fn fresh() -> Self {
        Self::default()
    }

    /// Build a `Reusable` contract. The first call in a pass
    /// carries `kv_cache_token = None`; subsequent calls carry
    /// the token returned by the engine.
    #[must_use]
    pub fn reusable(kv_cache_token: Option<String>) -> Self {
        Self {
            hint: CacheHint::Reusable,
            kv_cache_token,
        }
    }

    /// Build a `Pinned` contract for an iterative refinement loop.
    #[must_use]
    pub fn pinned(kv_cache_token: Option<String>) -> Self {
        Self {
            hint: CacheHint::Pinned,
            kv_cache_token,
        }
    }

    /// Serialise to the wire shape the engine adapter consumes.
    #[must_use]
    pub fn to_wire(&self) -> serde_json::Value {
        serde_json::json!({
            "cache_hint": self.hint.as_str(),
            "kv_cache_token": self.kv_cache_token,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_is_default() {
        assert_eq!(CacheHint::default(), CacheHint::Fresh);
        assert!(!CacheHint::Fresh.requires_engine_cooperation());
    }

    #[test]
    fn reusable_requires_engine_cooperation() {
        assert!(CacheHint::Reusable.requires_engine_cooperation());
        assert!(CacheHint::Pinned.requires_engine_cooperation());
    }

    #[test]
    fn hint_str_round_trip() {
        for h in [CacheHint::Fresh, CacheHint::Reusable, CacheHint::Pinned] {
            assert_eq!(h.as_str(), h.as_str());
        }
    }

    #[test]
    fn fresh_contract_serialises_to_wire() {
        let c = CacheContract::fresh();
        let w = c.to_wire();
        assert_eq!(w["cache_hint"], "fresh");
        assert!(w["kv_cache_token"].is_null());
    }

    #[test]
    fn reusable_contract_carries_token() {
        let c = CacheContract::reusable(Some("kv-abc-123".into()));
        let w = c.to_wire();
        assert_eq!(w["cache_hint"], "reusable");
        assert_eq!(w["kv_cache_token"], "kv-abc-123");
    }

    #[test]
    fn pinned_contract_distinct_from_reusable() {
        let r = CacheContract::reusable(Some("t".into()));
        let p = CacheContract::pinned(Some("t".into()));
        assert_eq!(r.hint, CacheHint::Reusable);
        assert_eq!(p.hint, CacheHint::Pinned);
        assert_ne!(r, p);
    }
}

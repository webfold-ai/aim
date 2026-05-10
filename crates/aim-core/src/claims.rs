//! JWT claim shapes for AIM-issued tokens.
//!
//! Mirrors the wire contract pinned in `wire-zeroid.md` (in
//! `sanguinehost/ferrousgate/docs/specs/`).

use serde::{Deserialize, Serialize};

/// Realm taxonomy from ferrousgate iter-13's `gateway-classify::Realm`.
///
/// AIM derives realm from the issuer URL of incoming tokens, not from
/// a self-asserted claim — adding a `realm` claim to a token is
/// forbidden per wire-zeroid §JWT-shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum Realm {
    /// External humans authenticated via Logto.
    Customer,
    /// Internal humans authenticated via Kanidm.
    Operator,
    /// Non-human identity issued by AIM.
    Agent,
    /// Unauthenticated.
    #[default]
    Anonymous,
}

/// One step in the RFC 8693 delegation chain. Ordered oldest → newest
/// when serialized as a `Vec<DelegationStep>`; on the wire the
/// equivalent is the *nested* `act` object structure (outermost =
/// current).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DelegationStep {
    pub principal_id: String,
    pub realm: Realm,
    pub issued_at_unix: u64,
}

/// Strongly-typed JWT claim set for AIM-issued tokens.
///
/// Per wire-zeroid §standard-claims:
/// - `iss` — issuer URL (matches OIDC discovery exactly)
/// - `sub` — SPIFFE URI for agent realm; `customer:<id>` / `operator:<id>` for human realms
/// - `aud` — non-empty array (mandatory per iter-17a §rec-1)
/// - `exp` — `iat + ≤ 300` seconds for AIM-issued tokens
/// - `jti` — UUIDv4 / v7 for replay defence + audit cross-reference
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    pub iss: String,
    pub sub: String,
    pub aud: Vec<String>,
    pub exp: u64,
    pub iat: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nbf: Option<u64>,
    pub jti: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<ActChain>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub may_act: Option<MayAct>,
}

/// RFC 8693 §4.1.5 `act` chain. Nested objects, outermost = current
/// actor, deepest = oldest. Flat-list inputs are non-conformant per
/// wire-zeroid §3.
///
/// Construction is via `ActChain::push_actor()`, which nests inward.
/// Parsing rejects flat arrays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActChain {
    pub sub: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<Box<ActChain>>,
}

/// RFC 8693 §4.4 `may_act` claim. Lives in *subject* tokens to
/// pre-authorise an actor for token-exchange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MayAct {
    pub sub: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
}

impl ActChain {
    /// Compute the chain depth. A leaf `act` (no nested `act`) is
    /// depth 1. The depth cap default is 3 per iter-17 §7.
    #[must_use]
    pub fn depth(&self) -> usize {
        match &self.act {
            None => 1,
            Some(inner) => 1 + inner.depth(),
        }
    }
}

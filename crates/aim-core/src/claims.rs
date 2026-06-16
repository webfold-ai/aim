//! JWT claim shapes for AIM-issued tokens.
//!
//! Mirrors the wire contract pinned in `wire-zeroid.md` (in
//! `sanguinehost/ferrousgate/docs/specs/`).

use crate::errors::CoreError;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Maximum issued-token TTL per iter-17 §15. AIM-issued tokens MUST
/// have `exp - iat <= MAX_TOKEN_TTL_SECONDS`.
pub const MAX_TOKEN_TTL_SECONDS: u64 = 300;


/// Realm taxonomy from ferrousgate iter-13's `gateway-classify::Realm`.
///
/// AIM derives realm from the issuer URL of incoming tokens, not from
/// a self-asserted claim — adding a `realm` claim to a token is
/// forbidden per wire-zeroid §JWT-shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum Realm {
    /// External humans authenticated via a peer customer-facing OIDC
    /// IdP (the issuer URL → `Customer` mapping is operator-controlled
    /// config; AIM is vendor-agnostic about which product fills the
    /// role).
    Customer,
    /// Internal humans / workforce authenticated via a peer
    /// workforce-facing OIDC IdP. As with `Customer`, the
    /// issuer-to-realm mapping is config; AIM doesn't care which
    /// directory backs it.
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
/// - `jti` — `UUIDv4` / v7 for replay defence + audit cross-reference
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

impl Claims {
    /// Construct a new claim set with policy-enforced TTL cap and
    /// auto-generated `jti`/`iat`.
    ///
    /// # Errors
    /// - `CoreError::Claim("aud must be non-empty")` per iter-17a §rec-1
    /// - `CoreError::Claim("ttl exceeds 300s")` per iter-17 §15
    /// - `CoreError::Claim("iss must not be empty")`
    /// - `CoreError::Claim("sub must not be empty")`
    pub fn new(
        iss: impl Into<String>,
        sub: impl Into<String>,
        aud: Vec<String>,
        ttl: Duration,
    ) -> Result<Self, CoreError> {
        let iss = iss.into();
        let sub = sub.into();
        if iss.is_empty() {
            return Err(CoreError::Claim("iss must not be empty"));
        }
        if sub.is_empty() {
            return Err(CoreError::Claim("sub must not be empty"));
        }
        if aud.is_empty() {
            return Err(CoreError::Claim("aud must be non-empty"));
        }
        let ttl_secs = ttl.as_secs();
        if ttl_secs == 0 {
            return Err(CoreError::Claim("ttl must be positive"));
        }
        if ttl_secs > MAX_TOKEN_TTL_SECONDS {
            return Err(CoreError::Claim("ttl exceeds 300s"));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| CoreError::Claim("system clock before epoch"))?
            .as_secs();
        Ok(Self {
            iss,
            sub,
            aud,
            exp: now + ttl_secs,
            iat: now,
            nbf: None,
            jti: Uuid::new_v4().to_string(),
            scope: None,
            act: None,
            may_act: None,
        })
    }

    /// Set the `scope` claim. Caller is responsible for attenuation.
    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }

    /// Attach an `act` chain (RFC 8693 §4.1.5).
    #[must_use]
    pub fn with_act(mut self, act: ActChain) -> Self {
        self.act = Some(act);
        self
    }

    /// Pre-authorise an actor (RFC 8693 §4.4 `may_act`).
    #[must_use]
    pub fn with_may_act(mut self, may_act: MayAct) -> Self {
        self.may_act = Some(may_act);
        self
    }

    /// Set the `nbf` claim (not-before).
    #[must_use]
    pub fn with_nbf(mut self, nbf_unix: u64) -> Self {
        self.nbf = Some(nbf_unix);
        self
    }

    /// Override `jti` (default is `Uuid::new_v4`). Useful for tests.
    #[must_use]
    pub fn with_jti(mut self, jti: impl Into<String>) -> Self {
        self.jti = jti.into();
        self
    }

    /// `act` chain depth (0 if no chain).
    #[must_use]
    pub fn delegation_depth(&self) -> usize {
        self.act.as_ref().map_or(0, ActChain::depth)
    }

    /// `true` when the act chain depth would exceed the policy cap
    /// after one more hop. Convenience for callers that need to
    /// reject before minting.
    #[must_use]
    pub fn would_exceed_depth(&self, max_depth: usize) -> bool {
        self.delegation_depth() + 1 > max_depth
    }

    /// Validate this claim set against AIM's invariants.
    ///
    /// # Errors
    /// Returns `CoreError::Claim` for any invariant violation. Use
    /// after deserializing an untrusted token.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.iss.is_empty() {
            return Err(CoreError::Claim("iss must not be empty"));
        }
        if self.sub.is_empty() {
            return Err(CoreError::Claim("sub must not be empty"));
        }
        if self.aud.is_empty() {
            return Err(CoreError::Claim("aud must be non-empty"));
        }
        if self.exp <= self.iat {
            return Err(CoreError::Claim("exp must be after iat"));
        }
        if self.exp - self.iat > MAX_TOKEN_TTL_SECONDS {
            return Err(CoreError::Claim("ttl exceeds 300s"));
        }
        if let Some(nbf) = self.nbf {
            if nbf > self.exp {
                return Err(CoreError::Claim("nbf must not be after exp"));
            }
        }
        if self.jti.is_empty() {
            return Err(CoreError::Claim("jti must not be empty"));
        }
        Ok(())
    }
}

impl ActChain {
    /// Construct a leaf chain (single actor, no inner chain).
    #[must_use]
    pub fn leaf(sub: impl Into<String>) -> Self {
        Self {
            sub: sub.into(),
            iss: None,
            act: None,
        }
    }

    /// Construct a leaf chain with an `iss` claim (used when the actor's
    /// realm is needed for downstream classification).
    #[must_use]
    pub fn leaf_with_iss(sub: impl Into<String>, iss: impl Into<String>) -> Self {
        Self {
            sub: sub.into(),
            iss: Some(iss.into()),
            act: None,
        }
    }

    /// Push a new outermost actor onto this chain.
    ///
    /// Per RFC 8693 §4.1.5: the outermost `act` is the *current* actor.
    /// `self` becomes nested inside the new outer actor — the
    /// existing chain is preserved as prior actors.
    ///
    /// ```ignore
    /// let chain = ActChain::leaf("agent-1")
    ///     .push_actor("agent-2", None);   // current actor = agent-2
    /// assert_eq!(chain.depth(), 2);
    /// assert_eq!(chain.current_actor(), "agent-2");
    /// assert_eq!(chain.root_actor(), "agent-1");
    /// ```
    #[must_use]
    pub fn push_actor(self, sub: impl Into<String>, iss: Option<String>) -> Self {
        Self {
            sub: sub.into(),
            iss,
            act: Some(Box::new(self)),
        }
    }

    /// Compute the chain depth. A leaf `act` (no nested `act`) is
    /// depth 1. The depth cap default is 3 per iter-17 §7.
    #[must_use]
    pub fn depth(&self) -> usize {
        match &self.act {
            None => 1,
            Some(inner) => 1 + inner.depth(),
        }
    }

    /// The current actor — the outermost `sub` per RFC 8693 §4.1.6.
    /// This is the only actor that policy decisions should consider;
    /// nested actors are informational.
    #[must_use]
    pub fn current_actor(&self) -> &str {
        &self.sub
    }

    /// The root actor — the deepest (oldest) `sub` in the chain. Used
    /// for forensic / audit trace, not for policy decisions.
    #[must_use]
    pub fn root_actor(&self) -> &str {
        match &self.act {
            None => &self.sub,
            Some(inner) => inner.root_actor(),
        }
    }

    /// Walk the chain outermost → innermost (current → oldest).
    /// Yields `(sub, iss)` tuples so callers can resolve realms.
    #[must_use] 
    pub fn walk(&self) -> ActChainWalker<'_> {
        ActChainWalker { next: Some(self) }
    }
}

/// Iterator over an `ActChain`, outermost-first.
pub struct ActChainWalker<'a> {
    next: Option<&'a ActChain>,
}

impl<'a> Iterator for ActChainWalker<'a> {
    type Item = (&'a str, Option<&'a str>);

    fn next(&mut self) -> Option<Self::Item> {
        let cur = self.next?;
        let item = (cur.sub.as_str(), cur.iss.as_deref());
        self.next = cur.act.as_deref();
        Some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_depth_is_one() {
        assert_eq!(ActChain::leaf("a").depth(), 1);
    }

    #[test]
    fn pushed_chain_depth_grows() {
        let c = ActChain::leaf("a").push_actor("b", None);
        assert_eq!(c.depth(), 2);
        let c = c.push_actor("c", None);
        assert_eq!(c.depth(), 3);
    }

    #[test]
    fn current_actor_is_outermost() {
        let c = ActChain::leaf("a").push_actor("b", None).push_actor("c", None);
        assert_eq!(c.current_actor(), "c");
    }

    #[test]
    fn root_actor_is_innermost() {
        let c = ActChain::leaf("a").push_actor("b", None).push_actor("c", None);
        assert_eq!(c.root_actor(), "a");
    }

    #[test]
    fn walk_yields_outermost_first() {
        let c = ActChain::leaf("a").push_actor("b", None).push_actor("c", None);
        let walked: Vec<&str> = c.walk().map(|(sub, _)| sub).collect();
        assert_eq!(walked, vec!["c", "b", "a"]);
    }

    #[test]
    fn walk_propagates_iss() {
        let c = ActChain::leaf_with_iss("a", "https://aim.example")
            .push_actor("b", Some("https://logto.example".into()));
        let walked: Vec<(&str, Option<&str>)> = c.walk().collect();
        assert_eq!(walked.len(), 2);
        assert_eq!(walked[0].0, "b");
        assert_eq!(walked[0].1, Some("https://logto.example"));
        assert_eq!(walked[1].0, "a");
        assert_eq!(walked[1].1, Some("https://aim.example"));
    }

    #[test]
    fn nested_serializes_to_act_object_not_array() {
        let c = ActChain::leaf("a").push_actor("b", None);
        let json = serde_json::to_value(&c).unwrap();
        assert!(json.get("act").is_some(), "nested act must be present");
        assert!(json["act"].is_object(), "act must be an object, not an array");
        assert_eq!(json["sub"], "b");
        assert_eq!(json["act"]["sub"], "a");
    }

    #[test]
    fn realm_default_is_anonymous() {
        assert_eq!(Realm::default(), Realm::Anonymous);
    }

    #[test]
    fn realm_serializes_pascal_case() {
        let json = serde_json::to_string(&Realm::Customer).unwrap();
        assert_eq!(json, "\"Customer\"");
    }

    #[test]
    fn delegation_step_round_trips() {
        let s = DelegationStep {
            principal_id: "agent-1".into(),
            realm: Realm::Agent,
            issued_at_unix: 1_700_000_000,
        };
        let j = serde_json::to_string(&s).unwrap();
        let r: DelegationStep = serde_json::from_str(&j).unwrap();
        assert_eq!(r, s);
    }

    // --------- Claims constructor + validation ---------

    fn ok_aud() -> Vec<String> {
        vec!["https://gateway.example".into()]
    }

    #[test]
    fn claims_new_succeeds_with_valid_inputs() {
        let c = Claims::new(
            "https://aim.example",
            "spiffe://x/agent/1",
            ok_aud(),
            Duration::from_secs(300),
        )
        .unwrap();
        assert_eq!(c.iss, "https://aim.example");
        assert_eq!(c.sub, "spiffe://x/agent/1");
        assert_eq!(c.aud, ok_aud());
        assert_eq!(c.exp - c.iat, 300);
        assert!(!c.jti.is_empty());
    }

    #[test]
    fn claims_new_rejects_empty_aud() {
        let err = Claims::new(
            "https://aim.example",
            "sub",
            vec![],
            Duration::from_secs(60),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Claim("aud must be non-empty")));
    }

    #[test]
    fn claims_new_rejects_ttl_over_cap() {
        let err = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(MAX_TOKEN_TTL_SECONDS + 1),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Claim("ttl exceeds 300s")));
    }

    #[test]
    fn claims_new_rejects_zero_ttl() {
        let err = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::ZERO,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Claim("ttl must be positive")));
    }

    #[test]
    fn claims_new_rejects_empty_iss() {
        let err = Claims::new("", "sub", ok_aud(), Duration::from_secs(60)).unwrap_err();
        assert!(matches!(err, CoreError::Claim("iss must not be empty")));
    }

    #[test]
    fn claims_new_rejects_empty_sub() {
        let err = Claims::new(
            "https://aim.example",
            "",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Claim("sub must not be empty")));
    }

    #[test]
    fn claims_with_scope_attaches() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap()
        .with_scope("hosting.read");
        assert_eq!(c.scope.as_deref(), Some("hosting.read"));
    }

    #[test]
    fn claims_with_act_grows_delegation_depth() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap()
        .with_act(ActChain::leaf("agent-a").push_actor("agent-b", None));
        assert_eq!(c.delegation_depth(), 2);
    }

    #[test]
    fn claims_no_act_has_zero_delegation_depth() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap();
        assert_eq!(c.delegation_depth(), 0);
    }

    #[test]
    fn claims_validate_passes_on_fresh_claims() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap();
        assert!(c.validate().is_ok());
    }

    #[test]
    fn claims_validate_rejects_exp_before_iat() {
        let mut c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap();
        c.exp = c.iat;
        assert!(matches!(c.validate(), Err(CoreError::Claim("exp must be after iat"))));
    }

    #[test]
    fn claims_validate_rejects_ttl_over_cap() {
        let mut c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap();
        c.exp = c.iat + MAX_TOKEN_TTL_SECONDS + 1;
        assert!(matches!(c.validate(), Err(CoreError::Claim("ttl exceeds 300s"))));
    }

    #[test]
    fn claims_validate_rejects_nbf_after_exp() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap();
        let bad = Claims {
            nbf: Some(c.exp + 1),
            ..c
        };
        assert!(matches!(bad.validate(), Err(CoreError::Claim("nbf must not be after exp"))));
    }

    #[test]
    fn claims_with_nbf_attaches() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap()
        .with_nbf(123);
        assert_eq!(c.nbf, Some(123));
    }

    #[test]
    fn claims_with_jti_overrides() {
        let c = Claims::new(
            "https://aim.example",
            "sub",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap()
        .with_jti("fixed-jti");
        assert_eq!(c.jti, "fixed-jti");
    }

    #[test]
    fn claims_round_trip_through_json() {
        let c = Claims::new(
            "https://aim.example",
            "spiffe://x/agent/1",
            ok_aud(),
            Duration::from_secs(60),
        )
        .unwrap()
        .with_scope("hosting.read")
        .with_act(ActChain::leaf("agent-a"));
        let j = serde_json::to_string(&c).unwrap();
        let r: Claims = serde_json::from_str(&j).unwrap();
        assert_eq!(r, c);
    }
}

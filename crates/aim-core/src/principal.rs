//! Locally-defined `Principal` / `Realm` / `DelegationStep` mirroring
//! the wire shape of ferrousgate's `gateway_classify` types.
//!
//! AIM ships standalone (Apache-2.0) — it must not depend on
//! ferrousgate's MIT-licensed `gateway-classify` crate. The wire
//! contract (JSON shape) is the canonical surface; Rust struct
//! identity is not. See `wire-zeroid.md` in the ferrousgate repo for
//! the wire-level invariants.

use serde::{Deserialize, Serialize};

/// Realm of authority that issued a [`Principal`]. Mirrors
/// `gateway_classify::Realm` exactly; default is [`Realm::Anonymous`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Realm {
    /// External humans authenticated via the customer `IdP` (`Logto`).
    Customer,
    /// Internal humans authenticated via the operator `IdP` (`Kanidm`).
    Operator,
    /// Non-human identity issued by an agent broker (`ZeroID`).
    Agent,
    /// Unauthenticated.
    #[default]
    Anonymous,
}

/// One link in a delegation chain — an earlier authority that
/// authorised the current principal. Populated from the RFC 8693
/// `act` chain on agent tokens.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DelegationStep {
    pub principal_id: String,
    pub realm: Realm,
    pub issued_at_unix: u64,
}

/// Identity of the caller. Backends that need richer types map this
/// to their domain shape; the trait surface is kept flat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Principal {
    pub id: String,
    pub roles: Vec<String>,
    #[serde(default)]
    pub realm: Realm,
    #[serde(default)]
    pub delegation_chain: Vec<DelegationStep>,
}

impl Principal {
    /// Construct an unauthenticated [`Principal`].
    #[must_use]
    pub fn anonymous() -> Self {
        Self::default()
    }

    /// Construct a principal with the given id and roles. Realm
    /// defaults to [`Realm::Anonymous`] and the delegation chain is
    /// empty; callers needing a richer principal should construct
    /// the struct directly.
    #[must_use]
    pub fn new(id: impl Into<String>, roles: Vec<String>) -> Self {
        Self {
            id: id.into(),
            roles,
            realm: Realm::Anonymous,
            delegation_chain: Vec::new(),
        }
    }

    /// Whether this principal is authenticated (has a non-empty id).
    #[must_use]
    pub fn is_authenticated(&self) -> bool {
        !self.id.is_empty()
    }

    /// Whether this principal holds the given role.
    #[must_use]
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|r| r == role)
    }

    /// Number of delegation hops. `0` for direct human / anonymous
    /// principals; `>= 1` for agents.
    #[must_use]
    pub fn delegation_depth(&self) -> usize {
        self.delegation_chain.len()
    }

    /// The earliest authority in the chain (the human who originally
    /// authorised the agent). `None` for non-delegated principals.
    #[must_use]
    pub fn delegation_root(&self) -> Option<&DelegationStep> {
        self.delegation_chain.first()
    }
}

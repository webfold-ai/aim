//! `may_act` enforcement (iter-17 §12).
//!
//! Before minting a composite token, the broker MUST verify the actor
//! is permitted to act on behalf of the subject. iter-17 §12 wires
//! this to `SpiceDB`'s `may_act_as` permission over the iter-13b agent
//! schema (the schema is a deploy artifact — the recipe applies it;
//! see `sanguinehost/agent-classify`'s `twn-aim-schema.zed`).
//!
//! - [`AllowAllMayActChecker`] — the no-op stub (default build). Use
//!   it only in dev / when `SpiceDB` isn't deployed.
//! - [`SpiceDbMayActChecker`] (feature `spicedb`) — the real checker;
//!   a thin wrapper over `authzed_rs::SpiceDbClient`.
//!
//! Error mapping per iter-17 §12:
//! - `SpiceDB` returns FALSE → [`MayActError::Denied`] → `invalid_grant`
//! - `SpiceDB` unreachable / errors → [`MayActError::Unavailable`] →
//!   `temporarily_unavailable` (NOT `invalid_grant` — operators must
//!   distinguish "you can't" from "we can't right now"). A
//!   misconfigured schema (no `may_act_as` permission) also fails
//!   this way, which is intentional: don't issue tokens when the
//!   authz backend can't answer.
//!
//! ## `SpiceDB` object-id convention
//!
//! Per iter-13b §8 the subject EUIDs are `twn/customer:<id>` /
//! `twn/operator:<id>` / `twn/agent:<id>`. AIM derives `<id>` as:
//! - customer/operator: the part after the `customer:` / `operator:`
//!   prefix (`customer:alice` → `alice`)
//! - agent: the last path component of the SPIFFE URI
//!   (`spiffe://tas.twn.network/agent/01HYY` → `01HYY`)
//! - anonymous: `twn/customer:anonymous`
//!
//! The deploy recipe's bootstrap relationships MUST use the same
//! convention.

use crate::verify::ResolvedToken;
use async_trait::async_trait;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MayActError {
    #[error("may_act denied for actor")]
    Denied,
    #[error("may_act check unavailable: {0}")]
    Unavailable(String),
}

#[async_trait]
pub trait MayActChecker: Send + Sync {
    /// Verify `actor_sub` is permitted to act on behalf of `subject`
    /// for the given `audience` (and optional fine-grained `resource`).
    ///
    /// # Errors
    /// `MayActError::Denied` if the policy forbids it;
    /// `MayActError::Unavailable` if the policy backend is unreachable.
    async fn check(
        &self,
        subject: &ResolvedToken,
        actor_sub: &str,
        audience: &[String],
        resource: Option<&str>,
    ) -> Result<(), MayActError>;
}

/// The no-op stub: always allows. **Not for production** — use only
/// in dev / when `SpiceDB` isn't deployed. The default AIM build wires
/// this; pass `--features spicedb` + `AIM_SPICEDB_ENDPOINT`/`AIM_SPICEDB_PSK`
/// for the real [`SpiceDbMayActChecker`].
#[derive(Clone, Debug, Default)]
pub struct AllowAllMayActChecker;

#[async_trait]
impl MayActChecker for AllowAllMayActChecker {
    async fn check(
        &self,
        _subject: &ResolvedToken,
        _actor_sub: &str,
        _audience: &[String],
        _resource: Option<&str>,
    ) -> Result<(), MayActError> {
        Ok(())
    }
}

/// The `(object_type, object_id)` `SpiceDB` pair for a resolved
/// principal, per the iter-13b §8 EUID convention. Only built when the
/// `spicedb` feature is on (or under `test`, for the unit test).
#[cfg(any(feature = "spicedb", test))]
fn spicedb_principal(realm: aim_core::Realm, id: &str) -> (&'static str, String) {
    use aim_core::Realm;
    match realm {
        Realm::Customer => (
            "twn/customer",
            id.split_once(':').map_or(id, |(_, rest)| rest).to_string(),
        ),
        Realm::Operator => (
            "twn/operator",
            id.split_once(':').map_or(id, |(_, rest)| rest).to_string(),
        ),
        Realm::Agent => (
            "twn/agent",
            // Last path component of the SPIFFE URI.
            id.rsplit('/').next().unwrap_or(id).to_string(),
        ),
        Realm::Anonymous => ("twn/customer", "anonymous".to_string()),
    }
}

// ─────────────────────── SpiceDbMayActChecker ──────────────────────

/// `may_act` enforcement backed by `SpiceDB` (iter-17 §12).
///
/// Checks `CheckPermission(twn/agent:<actor>, "may_act_as", twn/<subject-realm>:<subject>)`.
/// The deployed schema must define `permission may_act_as` on
/// `twn/agent` (e.g. `permission may_act_as = delegated_from + parent_agent->may_act_as`);
/// see `sanguinehost/agent-classify`'s `twn-aim-schema.zed`. If the
/// permission name doesn't exist (schema mismatch), the check errors →
/// `MayActError::Unavailable` → the broker returns
/// `temporarily_unavailable` and refuses to mint — fail-loud, not
/// fail-open.
#[cfg(feature = "spicedb")]
pub struct SpiceDbMayActChecker {
    client: authzed_rs::client::SpiceDbClient,
}

#[cfg(feature = "spicedb")]
impl SpiceDbMayActChecker {
    /// Wrap an existing `SpiceDbClient`.
    #[must_use]
    pub fn new(client: authzed_rs::client::SpiceDbClient) -> Self {
        Self { client }
    }

    /// Connect to `endpoint` with `preshared_key` (the `SpiceDB`
    /// `--grpc-preshared-key`) and wrap the resulting client.
    ///
    /// # Errors
    /// [`MayActError::Unavailable`] if the connection fails.
    pub async fn connect(endpoint: &str, preshared_key: &str) -> Result<Self, MayActError> {
        let client = authzed_rs::client::SpiceDbClient::connect(endpoint, preshared_key)
            .await
            .map_err(|e| MayActError::Unavailable(format!("spicedb connect: {e}")))?;
        Ok(Self { client })
    }
}

#[cfg(feature = "spicedb")]
#[async_trait]
impl MayActChecker for SpiceDbMayActChecker {
    async fn check(
        &self,
        subject: &ResolvedToken,
        actor_sub: &str,
        _audience: &[String],
        _resource: Option<&str>,
    ) -> Result<(), MayActError> {
        // Resource = the agent doing the acting; subject = the
        // principal it's acting for. (Audience/resource-scoped may_act
        // is a future schema refinement — the iter-13b schema models
        // agent↔principal delegation, not audience scoping; ferrousgate's
        // gateway-classify does the per-resource gate at call time.)
        let actor_id = actor_sub.rsplit('/').next().unwrap_or(actor_sub);
        let (subj_type, subj_id) = spicedb_principal(subject.realm, &subject.id);
        let allowed = self
            .client
            .check_permission("twn/agent", actor_id, "may_act_as", subj_type, &subj_id)
            .await
            .map_err(|e| MayActError::Unavailable(format!("spicedb check_permission: {e}")))?;
        if allowed {
            Ok(())
        } else {
            Err(MayActError::Denied)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::Realm;

    #[test]
    fn spicedb_principal_mapping() {
        assert_eq!(
            spicedb_principal(Realm::Customer, "customer:alice"),
            ("twn/customer", "alice".to_string())
        );
        assert_eq!(
            spicedb_principal(Realm::Operator, "operator:bob"),
            ("twn/operator", "bob".to_string())
        );
        assert_eq!(
            spicedb_principal(Realm::Agent, "spiffe://tas.twn.network/agent/01HYY"),
            ("twn/agent", "01HYY".to_string())
        );
        assert_eq!(
            spicedb_principal(Realm::Anonymous, "anything"),
            ("twn/customer", "anonymous".to_string())
        );
        // A customer id with no `:` prefix is passed through verbatim.
        assert_eq!(
            spicedb_principal(Realm::Customer, "alice"),
            ("twn/customer", "alice".to_string())
        );
    }

    #[cfg(feature = "spicedb")]
    #[tokio::test]
    #[ignore = "needs a running SpiceDB via AIM_SPICEDB_ENDPOINT + AIM_SPICEDB_PSK with the twn-aim schema applied"]
    async fn spicedb_checker_against_live_server() {
        let endpoint = std::env::var("AIM_SPICEDB_ENDPOINT").expect("AIM_SPICEDB_ENDPOINT");
        let psk = std::env::var("AIM_SPICEDB_PSK").expect("AIM_SPICEDB_PSK");
        let checker = SpiceDbMayActChecker::connect(&endpoint, &psk).await.unwrap();
        // Build a minimal subject (customer alice). The schema fixture
        // is expected to grant agent:bot may_act_as customer:alice.
        let subject = ResolvedToken {
            id: "customer:alice".into(),
            realm: Realm::Customer,
            iss: "https://logto.example".into(),
            aud: vec!["https://gateway.example".into()],
            exp: 0,
            iat: 0,
            jti: "x".into(),
            scope: None,
            act: None,
            may_act: None,
            delegation_chain: Vec::new(),
        };
        // Allowed when the fixture relationship exists; the test
        // harness is responsible for the fixture.
        let r = checker.check(&subject, "spiffe://x/agent/bot", &subject.aud, None).await;
        // We only assert it doesn't error in a way that means
        // "backend unavailable" — a Denied is a legitimate outcome if
        // the fixture isn't loaded.
        assert!(!matches!(r, Err(MayActError::Unavailable(_))), "{r:?}");
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::Mutex;

    /// A configurable checker for tests: programmable to allow, deny,
    /// or report unavailable.
    pub(crate) struct MockMayActChecker {
        outcome: Mutex<Outcome>,
    }

    #[derive(Clone)]
    pub(crate) enum Outcome {
        Allow,
        Deny,
        Unavailable(String),
    }

    impl MockMayActChecker {
        pub(crate) fn new(outcome: Outcome) -> Self {
            Self {
                outcome: Mutex::new(outcome),
            }
        }
    }

    #[async_trait]
    impl MayActChecker for MockMayActChecker {
        async fn check(
            &self,
            _subject: &ResolvedToken,
            _actor_sub: &str,
            _audience: &[String],
            _resource: Option<&str>,
        ) -> Result<(), MayActError> {
            match self.outcome.lock().unwrap().clone() {
                Outcome::Allow => Ok(()),
                Outcome::Deny => Err(MayActError::Denied),
                Outcome::Unavailable(m) => Err(MayActError::Unavailable(m)),
            }
        }
    }
}

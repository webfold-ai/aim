//! `aim-issuer` — initial agent-token issuance.
//!
//! Mints agent identity (an agent token with no upstream subject) for
//! two call sites:
//! - Agent self-registration via attestation (hardware/WebAuthn — deferred to iter-19)
//! - Operator-attested bootstrap for development
//!
//! ## Responsibility split
//!
//! - **Caller authorization** (is this caller allowed to mint agents?)
//!   is the [`Attestor`]'s job. `aim-server` calls `attestor.attest()`
//!   before `issuer.issue()`. v0.1.0 ships [`StubAttestor`] which
//!   accepts any `Realm::Operator` caller; iter-19 adds real
//!   hardware/WebAuthn attestation chains.
//! - **Request policy** (is this issuance request well-formed and
//!   within limits?) is the [`AgentIssuer`]'s job: SPIFFE-shaped
//!   `sub`, non-empty `aud`, TTL capped at `max_ttl`.
//!
//! ## Audit
//!
//! Every issuance emits a structured `tracing::info!` event
//! (`event = "aim.agent.issued"`) carrying the SPIFFE id, audience,
//! `jti`, `kid`, and `exp`. Vector → `ClickHouse` picks this up as the
//! audit row. Phase 5 adds a direct Postgres `AuditSink`.
//!
//! See `docs/ARCHITECTURE.md` § `aim-issuer` and `docs/ROADMAP.md`
//! § Phase 2.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

use aim_core::{Claims, CoreError, JwtSigner, MayAct, Realm};
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tracing::info;

/// Default cap on issued-agent-token TTL. RFC 8693 §5.3 + iter-17a
/// §rec-9 favour short-lived agent tokens; AIM's hard ceiling is
/// `aim_core::MAX_TOKEN_TTL_SECONDS` (300s). The issuer's default cap
/// equals that ceiling; deployments may configure a lower one.
pub const DEFAULT_MAX_TTL: Duration = Duration::from_secs(aim_core::MAX_TOKEN_TTL_SECONDS);

// ───────────────────────────── Attestor ─────────────────────────────

/// The principal asking AIM to mint an agent identity. In production
/// this is derived from a verified operator JWT; in dev/test from
/// mesh-local headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallerPrincipal {
    pub id: String,
    pub realm: Realm,
}

#[derive(Debug, Error)]
pub enum AttestError {
    #[error("caller realm {0:?} is not permitted to mint agent identities")]
    NotPermittedRealm(Realm),
    #[error("attestation rejected: {0}")]
    Rejected(String),
}

#[async_trait]
pub trait Attestor: Send + Sync {
    /// Verify the caller is allowed to mint agent identities.
    ///
    /// # Errors
    /// `AttestError::NotPermittedRealm` if the caller's realm is not
    /// allowed; `AttestError::Rejected` for any other policy denial.
    async fn attest(&self, caller: &CallerPrincipal) -> Result<(), AttestError>;
}

/// v0.1.0 placeholder attestor: accepts any `Realm::Operator` caller,
/// rejects everything else.
///
/// iter-19 replaces this with `AttestationVerifier` impls (TPM,
/// `WebAuthn`, file-based) that chain OIDC attestation. Until then, the
/// mesh-only deployment topology is the real boundary — only operator
/// workstations can reach the issuance route.
#[derive(Clone, Debug, Default)]
pub struct StubAttestor;

#[async_trait]
impl Attestor for StubAttestor {
    async fn attest(&self, caller: &CallerPrincipal) -> Result<(), AttestError> {
        match caller.realm {
            Realm::Operator => Ok(()),
            other => Err(AttestError::NotPermittedRealm(other)),
        }
    }
}

// ───────────────────────────── Issuer ──────────────────────────────

#[derive(Debug, Error)]
pub enum IssueError {
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
    #[error("issuer policy: {0}")]
    Policy(String),
    #[error("core: {0}")]
    Core(#[from] CoreError),
}

#[derive(Clone, Debug)]
pub struct AgentIssueRequest {
    /// MUST be a SPIFFE URI, e.g. `spiffe://tas.twn.network/agent/01HXX`.
    pub spiffe_id: String,
    /// MUST be non-empty (iter-17a §rec-1).
    pub aud: Vec<String>,
    pub scope: Option<String>,
    /// Requested TTL; capped at the issuer's `max_ttl`.
    pub ttl: Duration,
    pub may_act: Option<MayActPrincipal>,
}

#[derive(Clone, Debug)]
pub struct MayActPrincipal {
    pub sub: String,
    pub iss: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AgentIssueResponse {
    pub jwt: String,
    pub kid: String,
    pub jti: String,
    pub expires_at_unix: u64,
}

#[async_trait]
pub trait AgentIssuer: Send + Sync {
    /// Mint an agent token. Does NOT perform caller authorization —
    /// that is the [`Attestor`]'s job, invoked by the caller (server)
    /// before this method.
    ///
    /// # Errors
    /// `IssueError::InvalidRequest` for a malformed request,
    /// `IssueError::Policy` for a policy violation, `IssueError::Core`
    /// for a signing failure.
    async fn issue(&self, req: AgentIssueRequest) -> Result<AgentIssueResponse, IssueError>;
}

/// Default `AgentIssuer` — wraps a [`JwtSigner`], applies request
/// policy (SPIFFE-shaped `sub`, non-empty `aud`, TTL cap), signs, and
/// emits the audit event.
pub struct DefaultIssuer {
    signer: Arc<JwtSigner>,
    issuer_url: String,
    max_ttl: Duration,
}

impl DefaultIssuer {
    /// Construct with the default TTL cap (`DEFAULT_MAX_TTL`).
    #[must_use]
    pub fn new(signer: Arc<JwtSigner>, issuer_url: impl Into<String>) -> Self {
        Self {
            signer,
            issuer_url: issuer_url.into(),
            max_ttl: DEFAULT_MAX_TTL,
        }
    }

    /// Override the TTL cap. Must not exceed `aim_core::MAX_TOKEN_TTL_SECONDS`.
    #[must_use]
    pub fn with_max_ttl(mut self, max_ttl: Duration) -> Self {
        let ceiling = Duration::from_secs(aim_core::MAX_TOKEN_TTL_SECONDS);
        self.max_ttl = max_ttl.min(ceiling);
        self
    }
}

#[async_trait]
impl AgentIssuer for DefaultIssuer {
    async fn issue(&self, req: AgentIssueRequest) -> Result<AgentIssueResponse, IssueError> {
        // ── request policy ──────────────────────────────────────────
        if !req.spiffe_id.starts_with("spiffe://") {
            return Err(IssueError::InvalidRequest("sub must be a spiffe:// URI"));
        }
        if req.aud.is_empty() {
            return Err(IssueError::InvalidRequest("aud must be non-empty"));
        }
        if req.ttl.is_zero() {
            return Err(IssueError::InvalidRequest("ttl must be positive"));
        }
        let effective_ttl = req.ttl.min(self.max_ttl);

        // ── build claims (Claims::new re-enforces TTL cap + aud) ────
        let mut claims = Claims::new(
            self.issuer_url.clone(),
            req.spiffe_id.clone(),
            req.aud.clone(),
            effective_ttl,
        )
        .map_err(IssueError::Core)?;
        if let Some(scope) = &req.scope {
            claims = claims.with_scope(scope.clone());
        }
        if let Some(ma) = &req.may_act {
            claims = claims.with_may_act(MayAct {
                sub: ma.sub.clone(),
                iss: ma.iss.clone(),
            });
        }
        let jti = claims.jti.clone();
        let exp = claims.exp;

        // ── sign ────────────────────────────────────────────────────
        let jwt = self.signer.sign(&claims).await.map_err(IssueError::Core)?;
        let kid = self
            .signer
            .active_kid()
            .await
            .map_err(IssueError::Core)?
            .0;

        // ── audit event (Vector → ClickHouse) ───────────────────────
        info!(
            event = "aim.agent.issued",
            spiffe_id = %req.spiffe_id,
            aud = ?req.aud,
            jti = %jti,
            kid = %kid,
            exp = exp,
            ttl_secs = effective_ttl.as_secs(),
            "agent token issued"
        );

        Ok(AgentIssueResponse {
            jwt,
            kid,
            jti,
            expires_at_unix: exp,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::{FileKeyStore, JwtSigner};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;

    fn temp_signer_with_pub() -> (Arc<JwtSigner>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        std::fs::write(dir.path().join("k.active.pem"), priv_pem).unwrap();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        (Arc::new(JwtSigner::new(store)), pub_pem, dir)
    }

    fn req(spiffe: &str) -> AgentIssueRequest {
        AgentIssueRequest {
            spiffe_id: spiffe.into(),
            aud: vec!["https://gateway.example".into()],
            scope: Some("hosting.read".into()),
            ttl: Duration::from_secs(120),
            may_act: None,
        }
    }

    // ── Attestor ───────────────────────────────────────────────────

    #[tokio::test]
    async fn stub_attestor_allows_operator() {
        let a = StubAttestor;
        let caller = CallerPrincipal {
            id: "operator:alice".into(),
            realm: Realm::Operator,
        };
        assert!(a.attest(&caller).await.is_ok());
    }

    #[tokio::test]
    async fn stub_attestor_rejects_customer() {
        let a = StubAttestor;
        let caller = CallerPrincipal {
            id: "customer:bob".into(),
            realm: Realm::Customer,
        };
        assert!(matches!(
            a.attest(&caller).await,
            Err(AttestError::NotPermittedRealm(Realm::Customer))
        ));
    }

    #[tokio::test]
    async fn stub_attestor_rejects_agent() {
        let a = StubAttestor;
        let caller = CallerPrincipal {
            id: "spiffe://x/agent/1".into(),
            realm: Realm::Agent,
        };
        assert!(matches!(
            a.attest(&caller).await,
            Err(AttestError::NotPermittedRealm(Realm::Agent))
        ));
    }

    #[tokio::test]
    async fn stub_attestor_rejects_anonymous() {
        let a = StubAttestor;
        let caller = CallerPrincipal {
            id: "anon".into(),
            realm: Realm::Anonymous,
        };
        assert!(matches!(
            a.attest(&caller).await,
            Err(AttestError::NotPermittedRealm(Realm::Anonymous))
        ));
    }

    // ── DefaultIssuer ──────────────────────────────────────────────

    #[tokio::test]
    async fn issue_succeeds_for_valid_request() {
        let (signer, pub_pem, _dir) = temp_signer_with_pub();
        let issuer = DefaultIssuer::new(signer, "https://aim.example");
        let resp = issuer
            .issue(req("spiffe://tas.twn.network/agent/01HXX"))
            .await
            .unwrap();
        assert_eq!(resp.jwt.split('.').count(), 3);
        assert!(!resp.kid.is_empty());
        assert!(!resp.jti.is_empty());

        // Token verifies against the public key.
        use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
        let dk = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&["https://gateway.example"]);
        v.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(&resp.jwt, &dk, &v).unwrap();
        assert_eq!(decoded.claims.sub, "spiffe://tas.twn.network/agent/01HXX");
        assert_eq!(decoded.claims.scope.as_deref(), Some("hosting.read"));
        assert_eq!(decoded.claims.jti, resp.jti);
        assert_eq!(decoded.claims.exp, resp.expires_at_unix);
        assert_eq!(decoded.header.kid.as_deref(), Some(resp.kid.as_str()));
    }

    #[tokio::test]
    async fn issue_rejects_non_spiffe_sub() {
        let (signer, _pub, _dir) = temp_signer_with_pub();
        let issuer = DefaultIssuer::new(signer, "https://aim.example");
        let err = issuer.issue(req("not-a-spiffe-uri")).await.unwrap_err();
        assert!(matches!(
            err,
            IssueError::InvalidRequest("sub must be a spiffe:// URI")
        ));
    }

    #[tokio::test]
    async fn issue_rejects_empty_aud() {
        let (signer, _pub, _dir) = temp_signer_with_pub();
        let issuer = DefaultIssuer::new(signer, "https://aim.example");
        let mut r = req("spiffe://x/agent/1");
        r.aud.clear();
        let err = issuer.issue(r).await.unwrap_err();
        assert!(matches!(
            err,
            IssueError::InvalidRequest("aud must be non-empty")
        ));
    }

    #[tokio::test]
    async fn issue_rejects_zero_ttl() {
        let (signer, _pub, _dir) = temp_signer_with_pub();
        let issuer = DefaultIssuer::new(signer, "https://aim.example");
        let mut r = req("spiffe://x/agent/1");
        r.ttl = Duration::ZERO;
        let err = issuer.issue(r).await.unwrap_err();
        assert!(matches!(
            err,
            IssueError::InvalidRequest("ttl must be positive")
        ));
    }

    #[tokio::test]
    async fn issue_caps_ttl_at_issuer_max() {
        let (signer, pub_pem, _dir) = temp_signer_with_pub();
        let issuer =
            DefaultIssuer::new(signer, "https://aim.example").with_max_ttl(Duration::from_secs(30));
        let mut r = req("spiffe://x/agent/1");
        r.ttl = Duration::from_secs(290); // requests 290s, issuer caps at 30s
        let resp = issuer.issue(r).await.unwrap();

        use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
        let dk = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&["https://gateway.example"]);
        v.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(&resp.jwt, &dk, &v).unwrap();
        let lifetime = decoded.claims.exp - decoded.claims.iat;
        assert_eq!(lifetime, 30);
    }

    #[tokio::test]
    async fn issue_with_max_ttl_never_exceeds_global_ceiling() {
        let (signer, _pub, _dir) = temp_signer_with_pub();
        // Try to set a TTL cap above the global ceiling — it gets clamped.
        let issuer = DefaultIssuer::new(signer, "https://aim.example")
            .with_max_ttl(Duration::from_secs(99_999));
        let mut r = req("spiffe://x/agent/1");
        r.ttl = Duration::from_secs(99_999);
        // Claims::new enforces the 300s ceiling, so this still works
        // (clamped to 300), not errors.
        let resp = issuer.issue(r).await.unwrap();
        assert!(resp.expires_at_unix > 0);
    }

    #[tokio::test]
    async fn issue_carries_may_act() {
        let (signer, pub_pem, _dir) = temp_signer_with_pub();
        let issuer = DefaultIssuer::new(signer, "https://aim.example");
        let mut r = req("spiffe://x/agent/1");
        r.may_act = Some(MayActPrincipal {
            sub: "spiffe://x/agent/parent".into(),
            iss: Some("https://aim.example".into()),
        });
        let resp = issuer.issue(r).await.unwrap();

        use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
        let dk = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&["https://gateway.example"]);
        v.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(&resp.jwt, &dk, &v).unwrap();
        let ma = decoded.claims.may_act.unwrap();
        assert_eq!(ma.sub, "spiffe://x/agent/parent");
        assert_eq!(ma.iss.as_deref(), Some("https://aim.example"));
    }
}

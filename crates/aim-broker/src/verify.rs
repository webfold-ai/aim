//! Subject / actor token verification.
//!
//! The broker accepts JWTs from three issuer **shapes**:
//!
//! - AIM itself, for the `Realm::Agent` (NHI) tokens it mints with
//!   SPIFFE URI subjects.
//! - Any conformant peer OIDC IdP configured as trusted for the
//!   `Realm::Customer` (external-human) issuer URL.
//! - Any conformant peer OIDC IdP configured as trusted for the
//!   `Realm::Operator` (workforce) issuer URL.
//!
//! The realm is **derived from the `iss` URL** via the operator-
//! controlled `(issuer, realm)` map — never self-asserted by the
//! token (see `wire-zeroid.md` §realm-classification). This is what
//! lets AIM stay vendor-agnostic about which product fills each
//! human-IdP slot: the token wire contract is JWKS-backed ES256 /
//! RS256 / EdDSA with a stable `sub` and non-empty `aud`.
//!
//! Verification resolves a token to a [`ResolvedToken`] carrying the
//! `sub`, the resolved [`Realm`], the parsed `act` chain, and the
//! flattened [`DelegationStep`] view.
//!
//! This module does *signature + standard-claim* verification only. It
//! does NOT enforce exchange-policy invariants (cross-realm, depth
//! cap, `may_act`, request-level `audience`) — those belong to the
//! exchange flow / the `/verify` endpoint in `lib.rs`.
//!
//! ## Relationship to `agent-identity-resolver`
//!
//! The ferrousgate-side `gateway-identity-resolver` crate (soon
//! `sanguinehost/agent-identity-resolver`) does the same job on the
//! *consumer* side. This is the broker's private copy — same realm
//! taxonomy, same `iss`-derives-realm rule — kept self-contained so a
//! clean AIM binary has no dependency on ferrousgate's crates. A
//! future iter may unify the two behind a shared crate (deferred).

use aim_core::{ActChain, Claims, DelegationStep, MayAct, Realm};
use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use jsonwebtoken::{decode, errors::ErrorKind, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::collections::HashMap;
use thiserror::Error;

/// Why a token failed verification. The variant names line up with the
/// `error` codes in `wire-zeroid.md` §HTTP-routes (`POST /verify`).
#[derive(Debug, Error)]
pub enum VerifyError {
    /// Cryptographic signature check failed.
    #[error("signature: {0}")]
    Signature(String),
    /// `exp` is in the past.
    #[error("expired")]
    Expired,
    /// `nbf` is in the future.
    #[error("not yet valid (nbf in the future)")]
    NotYetValid,
    /// `iss` is not one of the configured trusted issuers.
    #[error("issuer mismatch: {got:?} is not a configured trusted issuer")]
    IssuerMismatch { got: String },
    /// The expected audience is not present in the token's `aud`.
    #[error("audience mismatch: expected {expected:?}, token aud = {got:?}")]
    AudienceMismatch { expected: String, got: Vec<String> },
    /// A required claim is absent.
    #[error("missing required claim: {0}")]
    MissingClaim(String),
    /// The token is not a well-formed ES256 JWS, or its claims don't
    /// deserialize (e.g. a flat-list `act` array, a non-ES256 `alg`).
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),
}

impl VerifyError {
    /// The `error` code string for the `/verify` wire response.
    #[must_use]
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::Signature(_) => "signature",
            Self::Expired => "expired",
            Self::NotYetValid => "not_yet_valid",
            Self::IssuerMismatch { .. } => "issuer_mismatch",
            Self::AudienceMismatch { .. } => "audience_mismatch",
            Self::MissingClaim(_) => "missing_claim",
            Self::UnsupportedFormat(_) => "unsupported_format",
        }
    }
}

/// Map a `jsonwebtoken` error to a [`VerifyError`].
fn from_jwt_err(e: &jsonwebtoken::errors::Error) -> VerifyError {
    match e.kind() {
        ErrorKind::InvalidSignature | ErrorKind::InvalidEcdsaKey | ErrorKind::InvalidKeyFormat => {
            VerifyError::Signature(e.to_string())
        }
        ErrorKind::ExpiredSignature => VerifyError::Expired,
        ErrorKind::ImmatureSignature => VerifyError::NotYetValid,
        ErrorKind::InvalidIssuer => VerifyError::IssuerMismatch {
            got: "(rejected by validator)".into(),
        },
        ErrorKind::InvalidAudience => VerifyError::AudienceMismatch {
            expected: "(set by validator)".into(),
            got: Vec::new(),
        },
        ErrorKind::MissingRequiredClaim(c) => VerifyError::MissingClaim(c.clone()),
        _ => VerifyError::UnsupportedFormat(e.to_string()),
    }
}

/// A JWT resolved to its identity + standard claims. Signature has
/// been verified against the issuer's key; `exp`/`nbf` checked. (The
/// `aud` claim is *not* checked here — callers that care check it.)
#[derive(Clone, Debug)]
pub struct ResolvedToken {
    /// `sub` claim. SPIFFE URI for agents; `customer:<id>` /
    /// `operator:<id>` for humans.
    pub id: String,
    /// Realm, derived from the `iss` URL via the issuer config.
    pub realm: Realm,
    pub iss: String,
    pub aud: Vec<String>,
    pub exp: u64,
    pub iat: u64,
    pub jti: String,
    pub scope: Option<String>,
    pub act: Option<ActChain>,
    pub may_act: Option<MayAct>,
    /// Flattened delegation chain, oldest → newest:
    /// `[<top-level subject>, <act step (root)>, …, <act step (current actor)>]`.
    /// For a token with no `act` chain this is just `[<subject>]`.
    ///
    /// `act`-chain steps are always agents in AIM's model (only agent
    /// identities go in `act`), so their realm is `Realm::Agent`. The
    /// standard RFC 8693 `act` encoding carries no per-step timestamp,
    /// so every step's `issued_at_unix` is the *enclosing token's*
    /// `iat` (a future iter could add a per-step `iat` extension).
    pub delegation_chain: Vec<DelegationStep>,
}

impl ResolvedToken {
    /// Chain depth of the `act` claim (0 if none).
    #[must_use]
    pub fn delegation_depth(&self) -> usize {
        self.act.as_ref().map_or(0, ActChain::depth)
    }

    /// `scope` split on whitespace (empty vec if no `scope`).
    #[must_use]
    pub fn scopes(&self) -> Vec<String> {
        self.scope
            .as_deref()
            .map(|s| s.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default()
    }
}

fn build_delegation_chain(c: &Claims, subject_realm: Realm) -> Vec<DelegationStep> {
    let mut chain = vec![DelegationStep {
        principal_id: c.sub.clone(),
        realm: subject_realm,
        issued_at_unix: c.iat,
    }];
    if let Some(act) = &c.act {
        // walk() yields current → oldest; reverse to oldest → current.
        let mut steps: Vec<&str> = act.walk().map(|(sub, _iss)| sub).collect();
        steps.reverse();
        for sub in steps {
            chain.push(DelegationStep {
                principal_id: sub.to_string(),
                realm: Realm::Agent,
                issued_at_unix: c.iat,
            });
        }
    }
    chain
}

/// One configured issuer: the URL we trust tokens from, the realm it
/// represents, and the key(s) we verify its signatures against.
pub struct IssuerConfig {
    pub url: String,
    pub realm: Realm,
    /// Verification keys, keyed by `kid`. A `None` kid (token header
    /// without a `kid`) falls back to `default_key`.
    pub keys: HashMap<String, DecodingKey>,
    /// Fallback key for tokens whose header carries no `kid`.
    pub default_key: DecodingKey,
}

impl IssuerConfig {
    /// Build from a single EC public-key PEM.
    ///
    /// # Errors
    /// [`VerifyError::UnsupportedFormat`] if the PEM is not a valid EC key.
    pub fn from_ec_pem(
        url: impl Into<String>,
        realm: Realm,
        pub_pem: &[u8],
    ) -> Result<Self, VerifyError> {
        let key = DecodingKey::from_ec_pem(pub_pem)
            .map_err(|e| VerifyError::UnsupportedFormat(format!("bad issuer PEM: {e}")))?;
        Ok(Self {
            url: url.into(),
            realm,
            keys: HashMap::new(),
            default_key: key,
        })
    }

    /// Build from an [`aim_core::Jwk`] (EC P-256). The JWK's `kid` is
    /// registered both as the kid-keyed entry and as the default key,
    /// so tokens with or without a matching `kid` header verify.
    ///
    /// # Errors
    /// [`VerifyError::UnsupportedFormat`] if the JWK's `x`/`y` are not
    /// valid P-256 coordinates.
    pub fn from_jwk(
        url: impl Into<String>,
        realm: Realm,
        jwk: &aim_core::Jwk,
    ) -> Result<Self, VerifyError> {
        let key = DecodingKey::from_ec_components(&jwk.x, &jwk.y)
            .map_err(|e| VerifyError::UnsupportedFormat(format!("bad JWK components: {e}")))?;
        let mut keys = HashMap::new();
        keys.insert(jwk.kid.clone(), key.clone());
        Ok(Self {
            url: url.into(),
            realm,
            keys,
            default_key: key,
        })
    }

    /// Add a key under a specific `kid` (for rotation windows).
    #[must_use]
    pub fn with_kid_key(mut self, kid: impl Into<String>, key: DecodingKey) -> Self {
        self.keys.insert(kid.into(), key);
        self
    }

    fn key_for_kid(&self, kid: Option<&str>) -> &DecodingKey {
        kid.and_then(|k| self.keys.get(k)).unwrap_or(&self.default_key)
    }
}

#[async_trait]
pub trait TokenVerifier: Send + Sync {
    /// Verify a JWT's signature and standard claims against a known
    /// trusted issuer; return the resolved token. Does NOT check the
    /// `aud` claim.
    ///
    /// # Errors
    /// [`VerifyError`] for any verification failure (unknown issuer,
    /// bad signature, expired, malformed, …).
    async fn verify(&self, jwt: &str) -> Result<ResolvedToken, VerifyError>;
}

/// In-memory verifier: a static map of issuer URL → [`IssuerConfig`].
/// A future impl can fetch + cache JWKS from `iss/.well-known/jwks.json`.
pub struct InMemoryVerifier {
    by_issuer: HashMap<String, IssuerConfig>,
}

impl InMemoryVerifier {
    #[must_use]
    pub fn new(configs: Vec<IssuerConfig>) -> Self {
        let by_issuer = configs.into_iter().map(|c| (c.url.clone(), c)).collect();
        Self { by_issuer }
    }
}

/// Minimal struct for peeking the `iss` claim without verifying.
#[derive(Deserialize)]
struct IssPeek {
    iss: String,
}

/// Minimal struct for peeking the JWT header's `kid` / `alg` without verifying.
#[derive(Deserialize)]
struct HeaderPeek {
    #[serde(default)]
    kid: Option<String>,
    #[serde(default)]
    alg: Option<String>,
}

fn b64_segment(seg: &str) -> Result<Vec<u8>, VerifyError> {
    URL_SAFE_NO_PAD
        .decode(seg)
        .map_err(|e| VerifyError::UnsupportedFormat(format!("bad base64url segment: {e}")))
}

#[async_trait]
impl TokenVerifier for InMemoryVerifier {
    async fn verify(&self, jwt: &str) -> Result<ResolvedToken, VerifyError> {
        // ── split the compact JWS ───────────────────────────────────
        let mut parts = jwt.split('.');
        let header_seg = parts
            .next()
            .ok_or_else(|| VerifyError::UnsupportedFormat("not a JWT".into()))?;
        let claims_seg = parts
            .next()
            .ok_or_else(|| VerifyError::UnsupportedFormat("not a JWT".into()))?;
        let _sig_seg = parts
            .next()
            .ok_or_else(|| VerifyError::UnsupportedFormat("not a JWT".into()))?;
        if parts.next().is_some() {
            return Err(VerifyError::UnsupportedFormat("too many JWT segments".into()));
        }

        // ── peek header (alg, kid) ──────────────────────────────────
        let header: HeaderPeek = serde_json::from_slice(&b64_segment(header_seg)?)
            .map_err(|e| VerifyError::UnsupportedFormat(format!("bad header JSON: {e}")))?;
        if header.alg.as_deref() != Some("ES256") {
            return Err(VerifyError::UnsupportedFormat(
                "only ES256 tokens are accepted".into(),
            ));
        }

        // ── peek iss → look up issuer config ────────────────────────
        let iss_peek: IssPeek = serde_json::from_slice(&b64_segment(claims_seg)?)
            .map_err(|e| VerifyError::UnsupportedFormat(format!("bad claims JSON: {e}")))?;
        let cfg = self
            .by_issuer
            .get(&iss_peek.iss)
            .ok_or_else(|| VerifyError::IssuerMismatch {
                got: iss_peek.iss.clone(),
            })?;

        // ── full verify with the issuer's key ───────────────────────
        let key = cfg.key_for_kid(header.kid.as_deref());
        let mut v = Validation::new(Algorithm::ES256);
        v.set_issuer(&[&cfg.url]);
        // We do NOT enforce the token's `aud` here — the exchange flow
        // checks request-level `audience`, and the `/verify` endpoint
        // checks `expected_audience` against the resolved `aud`.
        v.validate_aud = false;
        let data = decode::<Claims>(jwt, key, &v).map_err(|e| from_jwt_err(&e))?;
        let c = data.claims;

        // A flat-list `act` array fails the `ActChain` (object) deser
        // above → ErrorKind::Json → VerifyError::UnsupportedFormat.

        let delegation_chain = build_delegation_chain(&c, cfg.realm);
        Ok(ResolvedToken {
            id: c.sub,
            realm: cfg.realm,
            iss: c.iss,
            aud: c.aud,
            exp: c.exp,
            iat: c.iat,
            jti: c.jti,
            scope: c.scope,
            act: c.act,
            may_act: c.may_act,
            delegation_chain,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::{FileKeyStore, JwtSigner};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;
    use std::sync::Arc;
    use std::time::Duration;

    /// Make a signer for issuer `iss` and a verifier that trusts it
    /// under `realm`. Returns (signer, verifier, _tmpdir).
    fn rig(iss: &str, realm: Realm) -> (Arc<JwtSigner>, InMemoryVerifier, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        std::fs::write(dir.path().join("k.active.pem"), priv_pem).unwrap();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(store));
        let cfg = IssuerConfig::from_ec_pem(iss, realm, pub_pem.as_bytes()).unwrap();
        let verifier = InMemoryVerifier::new(vec![cfg]);
        (signer, verifier, dir)
    }

    #[tokio::test]
    async fn verifies_a_well_formed_token() {
        let (signer, verifier, _d) = rig("https://aim.example", Realm::Agent);
        let claims = Claims::new(
            "https://aim.example",
            "spiffe://x/agent/1",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap()
        .with_scope("hosting.read hosting.write");
        let jwt = signer.sign(&claims).await.unwrap();

        let resolved = verifier.verify(&jwt).await.unwrap();
        assert_eq!(resolved.id, "spiffe://x/agent/1");
        assert_eq!(resolved.realm, Realm::Agent);
        assert_eq!(resolved.iss, "https://aim.example");
        assert_eq!(resolved.scopes(), vec!["hosting.read", "hosting.write"]);
        assert_eq!(resolved.delegation_depth(), 0);
        assert!(!resolved.jti.is_empty());
        // delegation_chain is just [the subject] for a chain-less token.
        assert_eq!(resolved.delegation_chain.len(), 1);
        assert_eq!(resolved.delegation_chain[0].principal_id, "spiffe://x/agent/1");
        assert_eq!(resolved.delegation_chain[0].realm, Realm::Agent);
    }

    #[tokio::test]
    async fn realm_comes_from_issuer_config_not_token() {
        // The realm reported is the one in the config matching the
        // token's iss, never anything self-asserted. (A `realm` claim
        // in the token, if present, would just be ignored.)
        let (signer, verifier, _d) = rig("https://kanidm.example", Realm::Operator);
        let claims = Claims::new(
            "https://kanidm.example",
            "operator:alice",
            vec!["https://aim.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        let jwt = signer.sign(&claims).await.unwrap();
        let resolved = verifier.verify(&jwt).await.unwrap();
        assert_eq!(resolved.realm, Realm::Operator);
        assert_eq!(resolved.id, "operator:alice");
    }

    #[tokio::test]
    async fn rejects_unknown_issuer() {
        let (signer, verifier, _d) = rig("https://aim.example", Realm::Agent);
        let claims = Claims::new(
            "https://evil.example",
            "spiffe://x/agent/1",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        let jwt = signer.sign(&claims).await.unwrap();
        let err = verifier.verify(&jwt).await.unwrap_err();
        assert!(matches!(err, VerifyError::IssuerMismatch { ref got } if got == "https://evil.example"));
        assert_eq!(err.wire_code(), "issuer_mismatch");
    }

    #[tokio::test]
    async fn rejects_wrong_signature() {
        let (_signer_x, verifier, _dx) = rig("https://aim.example", Realm::Agent);
        // A second signer, different key, same iss claim.
        let dir2 = tempfile::tempdir().unwrap();
        let sk2 = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        std::fs::write(
            dir2.path().join("k.active.pem"),
            sk2.to_pkcs8_pem(LineEnding::LF).unwrap(),
        )
        .unwrap();
        let signer2 = JwtSigner::new(Arc::new(FileKeyStore::load(dir2.path()).unwrap()));
        let claims = Claims::new(
            "https://aim.example", // claims to be the trusted issuer
            "spiffe://x/agent/1",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        let jwt = signer2.sign(&claims).await.unwrap();
        let err = verifier.verify(&jwt).await.unwrap_err();
        assert!(matches!(err, VerifyError::Signature(_)));
        assert_eq!(err.wire_code(), "signature");
    }

    #[tokio::test]
    async fn rejects_expired_token() {
        let (signer, verifier, _d) = rig("https://aim.example", Realm::Agent);
        let mut claims = Claims::new(
            "https://aim.example",
            "spiffe://x/agent/1",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        // Backdate so exp is in the past (exp still > iat, so
        // JwtSigner.sign's validate() passes).
        claims.iat -= 1000;
        claims.exp -= 1000;
        let jwt = signer.sign(&claims).await.unwrap();
        let err = verifier.verify(&jwt).await.unwrap_err();
        assert!(matches!(err, VerifyError::Expired));
        assert_eq!(err.wire_code(), "expired");
    }

    #[tokio::test]
    async fn rejects_non_jwt_input() {
        let (_s, verifier, _d) = rig("https://aim.example", Realm::Agent);
        assert!(matches!(
            verifier.verify("garbage").await.unwrap_err(),
            VerifyError::UnsupportedFormat(_)
        ));
        assert!(matches!(
            verifier.verify("a.b").await.unwrap_err(),
            VerifyError::UnsupportedFormat(_)
        ));
        assert!(matches!(
            verifier.verify("not.a.jwt.at.all").await.unwrap_err(),
            VerifyError::UnsupportedFormat(_)
        ));
    }

    #[tokio::test]
    async fn carries_act_chain_and_builds_delegation_chain() {
        let (signer, verifier, _d) = rig("https://aim.example", Realm::Agent);
        // A composite-shaped token: subject is a customer, act chain is
        // [root agent, leaf agent] (leaf = current actor).
        // Note: cfg.realm here is Agent, so the subject's resolved
        // realm is Agent in this test rig — fine for exercising the
        // chain-building logic; realm-per-issuer is covered elsewhere.
        let claims = Claims::new(
            "https://aim.example",
            "customer:alice",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap()
        .with_act(
            ActChain::leaf_with_iss("spiffe://x/agent/root", "https://aim.example")
                .push_actor("spiffe://x/agent/leaf", Some("https://aim.example".into())),
        );
        let jwt = signer.sign(&claims).await.unwrap();
        let resolved = verifier.verify(&jwt).await.unwrap();

        assert_eq!(resolved.delegation_depth(), 2);
        let act = resolved.act.as_ref().unwrap();
        assert_eq!(act.current_actor(), "spiffe://x/agent/leaf");
        assert_eq!(act.root_actor(), "spiffe://x/agent/root");

        // delegation_chain: [subject, root agent, leaf agent] (oldest → newest).
        let dc = &resolved.delegation_chain;
        assert_eq!(dc.len(), 3);
        assert_eq!(dc[0].principal_id, "customer:alice");
        assert_eq!(dc[1].principal_id, "spiffe://x/agent/root");
        assert_eq!(dc[1].realm, Realm::Agent);
        assert_eq!(dc[2].principal_id, "spiffe://x/agent/leaf");
        assert_eq!(dc[2].realm, Realm::Agent);
        // all steps carry the enclosing token's iat
        assert!(dc.iter().all(|s| s.issued_at_unix == resolved.iat));
    }
}

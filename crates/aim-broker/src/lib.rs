//! `aim-broker` — RFC 8693 token-exchange grant.
//!
//! See `docs/ARCHITECTURE.md` § `aim-broker` for the request flow and
//! `docs/ROADMAP.md` § Phase 3.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

mod audit;
mod mayact;
mod verify;

#[cfg(feature = "postgres")]
mod pg_idempotency;

pub use audit::{
    AgentUsageSink, BrokerEventContext, BrokerEventContextBuilder, InMemorySink, JsonLinesSink,
    NoopSink,
};
pub use mayact::{AllowAllMayActChecker, MayActChecker, MayActError};
#[cfg(feature = "spicedb")]
pub use mayact::SpiceDbMayActChecker;
#[cfg(feature = "postgres")]
pub use pg_idempotency::PostgresIdempotency;
pub use verify::{InMemoryVerifier, IssuerConfig, ResolvedToken, TokenVerifier, VerifyError};

use aim_core::{ActChain, Claims, CoreError, IdempotencyStore, JwtSigner, MayAct, Realm};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tracing::info;

/// The only `requested_token_type` AIM honours.
pub const JWT_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:jwt";
/// RFC 8693 token-exchange grant type.
pub const TOKEN_EXCHANGE_GRANT: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
/// Default delegation-depth cap.
pub const DEFAULT_MAX_DEPTH: usize = 3;
/// Idempotency cache TTL (≥ 24h).
pub const IDEMPOTENCY_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Replay-defence window for actor-token `jti`.
pub const ACTOR_JTI_TTL: Duration = Duration::from_secs(5 * 60);
/// Composite-token lifetime (`exp - iat ≤ 300`).
pub const COMPOSITE_TTL: Duration = Duration::from_secs(aim_core::MAX_TOKEN_TTL_SECONDS);

// ───────────────────────────── errors ──────────────────────────────

#[derive(Debug, Error)]
pub enum BrokerError {
    /// Wrong `grant_type` (RFC 8693 §2.1).
    #[error("invalid_request: unsupported grant_type")]
    UnsupportedGrantType,
    /// `audience` parameter absent or empty.
    #[error("invalid_target: audience required")]
    AudienceRequired,
    /// `Idempotency-Key` header absent.
    #[error("invalid_request: idempotency-key required")]
    IdempotencyKeyRequired,
    /// Cross-realm exchange denied.
    #[error("invalid_target: cross-realm exchange denied ({subject_realm:?} → {audience_realm:?})")]
    CrossRealm {
        subject_realm: Realm,
        audience_realm: Realm,
    },
    /// Depth cap exceeded.
    #[error("invalid_request: delegation_depth would be {got}, exceeds max={max}")]
    DepthExceeded { got: usize, max: usize },
    /// `actor_token` absent for an agent-realm audience.
    #[error("invalid_request: actor_token required for agent-realm audience")]
    ActorTokenRequired,
    /// `actor_token` is present but not an agent-realm token, or its
    /// `sub` is not a SPIFFE URI, or its TTL/jti are malformed.
    #[error("invalid_grant: actor_token: {0}")]
    ActorToken(String),
    /// Replay of an `actor_token` `jti` within the window.
    #[error("invalid_grant: actor_token replayed")]
    ActorReplay,
    /// `subject_token` failed verification.
    #[error("invalid_grant: subject_token: {0}")]
    SubjectToken(String),
    /// `requested_token_type` other than `urn:...:jwt`.
    #[error("invalid_request: requested_token_type unsupported (only urn:ietf:params:oauth:token-type:jwt)")]
    UnsupportedRequestedTokenType,
    /// `SpiceDB` `may_act_as` denied.
    #[error("invalid_grant: may_act denied")]
    MayActDenied,
    /// `may_act` policy backend unreachable (maps to
    /// `temporarily_unavailable`, NOT `invalid_grant`).
    #[error("temporarily_unavailable: may_act check: {0}")]
    MayActUnavailable(String),
    #[error("server_error: core: {0}")]
    Core(#[from] CoreError),
}

impl From<VerifyError> for BrokerError {
    /// A verification failure on a *subject* token maps to
    /// `invalid_grant` (the same code as `SubjectToken`). The actor
    /// path constructs `ActorToken` directly via `.map_err`, so this
    /// `From` is only hit on the subject-token `?`.
    fn from(e: VerifyError) -> Self {
        BrokerError::SubjectToken(e.to_string())
    }
}

impl BrokerError {
    /// The RFC 6749 / RFC 8693 `error` code for this failure.
    #[must_use]
    pub fn oauth_error_code(&self) -> &'static str {
        match self {
            Self::UnsupportedGrantType
            | Self::IdempotencyKeyRequired
            | Self::DepthExceeded { .. }
            | Self::ActorTokenRequired
            | Self::UnsupportedRequestedTokenType => "invalid_request",
            Self::AudienceRequired | Self::CrossRealm { .. } => "invalid_target",
            Self::ActorToken(_)
            | Self::ActorReplay
            | Self::SubjectToken(_)
            | Self::MayActDenied => "invalid_grant",
            Self::MayActUnavailable(_) => "temporarily_unavailable",
            Self::Core(_) => "server_error",
        }
    }

    /// Suggested HTTP status code.
    #[must_use]
    pub fn http_status(&self) -> u16 {
        match self {
            Self::MayActUnavailable(_) => 503,
            Self::Core(_) => 500,
            _ => 400,
        }
    }
}

// ─────────────────────── request / response ────────────────────────

#[derive(Clone, Debug, Deserialize)]
pub struct ExchangeRequest {
    pub grant_type: String,
    pub subject_token: String,
    pub subject_token_type: String,
    #[serde(default)]
    pub actor_token: Option<String>,
    #[serde(default)]
    pub actor_token_type: Option<String>,
    /// One or more audience identifiers. Required, non-empty.
    pub audience: Vec<String>,
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub requested_token_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExchangeResponse {
    pub access_token: String,
    pub issued_token_type: String,
    pub token_type: String,
    pub expires_in: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

// ────────────────────────────── broker ─────────────────────────────

/// Configuration for the broker.
pub struct BrokerConfig {
    /// AIM's own issuer URL — the `iss` of every composite token AIM mints.
    pub issuer_url: String,
    /// Audience URL → the realm it represents. An audience NOT in this
    /// map is treated as a generic resource (no cross-realm
    /// restriction). Map entries for operator/customer surfaces gate
    /// the cross-realm rule.
    pub audience_realms: HashMap<String, Realm>,
    /// Delegation-depth cap. Defaults to [`DEFAULT_MAX_DEPTH`].
    pub max_depth: usize,
}

impl BrokerConfig {
    #[must_use]
    pub fn new(issuer_url: impl Into<String>) -> Self {
        Self {
            issuer_url: issuer_url.into(),
            audience_realms: HashMap::new(),
            max_depth: DEFAULT_MAX_DEPTH,
        }
    }

    #[must_use]
    pub fn with_audience_realm(mut self, audience: impl Into<String>, realm: Realm) -> Self {
        self.audience_realms.insert(audience.into(), realm);
        self
    }

    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }
}

pub struct Broker {
    signer: Arc<JwtSigner>,
    verifier: Arc<dyn TokenVerifier>,
    idempotency: Arc<dyn IdempotencyStore>,
    may_act: Arc<dyn MayActChecker>,
    config: BrokerConfig,
    /// Optional agent-usage event sink. When set, the broker emits
    /// one `ptyktos.agent_usage.v1` event per successful exchange.
    /// Default is [`NoopSink`] (no emission).
    audit_sink: Arc<dyn AgentUsageSink>,
}

impl Broker {
    #[must_use]
    pub fn new(
        signer: Arc<JwtSigner>,
        verifier: Arc<dyn TokenVerifier>,
        idempotency: Arc<dyn IdempotencyStore>,
        may_act: Arc<dyn MayActChecker>,
        config: BrokerConfig,
    ) -> Self {
        Self {
            signer,
            verifier,
            idempotency,
            may_act,
            config,
            audit_sink: Arc::new(NoopSink),
        }
    }

    /// Install an [`AgentUsageSink`]. Replaces any previously-set
    /// sink. Cheap to call (the trait object is `Arc`-shared).
    #[must_use]
    pub fn with_audit_sink(mut self, sink: Arc<dyn AgentUsageSink>) -> Self {
        self.audit_sink = sink;
        self
    }

    /// Execute one RFC 8693 token-exchange.
    ///
    /// `idempotency_key` MUST be present (the caller — `aim-server` —
    /// enforces the header's presence and passes `None`-equivalent
    /// only when truly absent; pass the key string here).
    ///
    /// # Errors
    /// See [`BrokerError`]; `oauth_error_code()` / `http_status()`
    /// map each variant to the wire response.
    // The flow is a deliberately linear 12-step pipeline (each step
    // numbered + commented); splitting it into helpers would obscure
    // the order more than the length does.
    #[allow(clippy::too_many_lines)]
    pub async fn exchange(
        &self,
        req: &ExchangeRequest,
        idempotency_key: Option<&str>,
    ) -> Result<ExchangeResponse, BrokerError> {
        let (resp, _fresh, _subject) = self.exchange_inner(req, idempotency_key).await?;
        Ok(resp)
    }

    /// Internal exchange implementation. Returns the response, a
    /// flag indicating whether this was a fresh exchange (true) or a
    /// cache hit (false), and the verified subject (None on cache
    /// hit, since the cached response didn't carry it). Used by
    /// [`Self::exchange`] (which discards both extras) and
    /// [`Self::exchange_with_audit`] (which uses them to populate
    /// the audit row).
    #[allow(clippy::too_many_lines)]
    async fn exchange_inner(
        &self,
        req: &ExchangeRequest,
        idempotency_key: Option<&str>,
    ) -> Result<(ExchangeResponse, bool, Option<ResolvedToken>), BrokerError> {
        // ── 0. grant + idempotency-key presence ─────────────────────
        if req.grant_type != TOKEN_EXCHANGE_GRANT {
            return Err(BrokerError::UnsupportedGrantType);
        }
        let key = idempotency_key.ok_or(BrokerError::IdempotencyKeyRequired)?;

        // ── 1. idempotency cache ────────────────────────────────────
        if let Some(cached) = self.idempotency.get(key).await? {
            // A 0-status sentinel means "this key is reserved but the
            // operation hasn't a stored body yet" — shouldn't happen
            // in practice; treat as a cache miss.
            if cached.status != 0 {
                if let Ok(resp) = serde_json::from_slice::<ExchangeResponse>(&cached.body) {
                    return Ok((resp, false, None));
                }
            }
        }

        // ── 2. requested_token_type ───────────────────
        if let Some(rtt) = &req.requested_token_type {
            if rtt != JWT_TOKEN_TYPE {
                return Err(BrokerError::UnsupportedRequestedTokenType);
            }
        }

        // ── 3. audience required + non-empty ───────────
        if req.audience.is_empty() {
            return Err(BrokerError::AudienceRequired);
        }

        // ── 4. verify subject_token ─────────────────────────────────
        let subject = self.verifier.verify(&req.subject_token).await?;

        // ── 5. depth cap ───────────────────────────────
        let prospective_depth = subject.delegation_depth() + 1; // +1 for the actor we add
        if prospective_depth > self.config.max_depth {
            return Err(BrokerError::DepthExceeded {
                got: prospective_depth,
                max: self.config.max_depth,
            });
        }

        // ── 6. determine the audience realm + cross-realm check ─────
        // An audience present in the map carries a realm; one absent
        // is a generic resource (no cross-realm restriction).
        let audience_realm = req
            .audience
            .iter()
            .find_map(|a| self.config.audience_realms.get(a).copied());

        if let Some(aud_realm) = audience_realm {
            // The "subject realm" for the cross-realm check is, for an
            // agent subject, the realm at the root of its act chain
            // (who originally authorised the agent). For a human
            // subject it's the subject's own realm. For a chain-less
            // agent subject it's ambiguous → treat as Anonymous, which
            // never matches Customer/Operator → reject.
            let effective_subject_realm = effective_subject_realm(&subject);
            // Allowed: same human realm on both sides; OR any audience
            // that maps to the Agent realm (the actor-token requirement
            // and may_act check are the guards) or the unusual
            // Anonymous-mapped audience. Everything else
            // (Customer→Operator, Operator→Customer, chain-less/
            // ambiguous agent → realm-mapped surface) is denied.
            let ok = matches!(
                (effective_subject_realm, aud_realm),
                (Realm::Customer, Realm::Customer)
                    | (Realm::Operator, Realm::Operator)
                    | (_, Realm::Agent | Realm::Anonymous)
            );
            if !ok {
                return Err(BrokerError::CrossRealm {
                    subject_realm: effective_subject_realm,
                    audience_realm: aud_realm,
                });
            }
        }

        // ── 7. actor_token ────────────────────────
        // Required when the audience maps to the Agent realm.
        let needs_actor = matches!(audience_realm, Some(Realm::Agent));
        let actor = match (&req.actor_token, needs_actor) {
            (None, true) => return Err(BrokerError::ActorTokenRequired),
            (None, false) => None,
            (Some(at), _) => {
                let resolved = self
                    .verifier
                    .verify(at)
                    .await
                    .map_err(|e| BrokerError::ActorToken(e.to_string()))?;
                // Must be an agent-realm token.
                if resolved.realm != Realm::Agent {
                    return Err(BrokerError::ActorToken(format!(
                        "expected Realm::Agent, got {:?}",
                        resolved.realm
                    )));
                }
                // sub must be a SPIFFE URI.
                if !resolved.id.starts_with("spiffe://") {
                    return Err(BrokerError::ActorToken("sub is not a spiffe:// URI".into()));
                }
                // TTL ≤ 300s.
                if resolved.exp.saturating_sub(resolved.iat) > aim_core::MAX_TOKEN_TTL_SECONDS {
                    return Err(BrokerError::ActorToken("ttl exceeds 300s".into()));
                }
                // jti required + replay-checked.
                if resolved.jti.is_empty() {
                    return Err(BrokerError::ActorToken("jti missing".into()));
                }
                let jti_key = format!("actor-jti:{}", resolved.jti);
                if self.idempotency.get(&jti_key).await?.is_some() {
                    return Err(BrokerError::ActorReplay);
                }
                self.idempotency
                    .put(
                        &jti_key,
                        aim_core::CachedResponse {
                            status: 0,
                            body: Vec::new(),
                        },
                        ACTOR_JTI_TTL,
                    )
                    .await?;
                Some(resolved)
            }
        };

        // ── 8. may_act check ──────────────────────────
        // The "actor identity" for the policy check: if an actor_token
        // was presented, its sub; otherwise the subject acts on its
        // own behalf (rare — only for non-agent audiences) and the
        // subject id is used.
        let actor_sub = actor.as_ref().map_or(subject.id.as_str(), |a| a.id.as_str());
        match self
            .may_act
            .check(&subject, actor_sub, &req.audience, req.resource.as_deref())
            .await
        {
            Ok(()) => {}
            Err(MayActError::Denied) => return Err(BrokerError::MayActDenied),
            Err(MayActError::Unavailable(m)) => return Err(BrokerError::MayActUnavailable(m)),
        }

        // ── 9. scope attenuation ──────────────────────
        let issued_scope = attenuate_scope(req.scope.as_deref(), subject.scope.as_deref());

        // ── 10. build the composite token ───────────────────────────
        // sub = subject.id (top-level subject preserved per §5).
        // act = the new actor nested over the subject's existing chain.
        let mut claims = Claims::new(
            self.config.issuer_url.clone(),
            subject.id.clone(),
            req.audience.clone(),
            COMPOSITE_TTL,
        )?;
        if let Some(s) = &issued_scope {
            claims = claims.with_scope(s.clone());
        }
        if let Some(act_tok) = &actor {
            let new_chain = match subject.act.clone() {
                Some(existing) => existing.push_actor(act_tok.id.clone(), Some(act_tok.iss.clone())),
                None => ActChain::leaf_with_iss(act_tok.id.clone(), act_tok.iss.clone()),
            };
            claims = claims.with_act(new_chain);
        } else if let Some(existing) = subject.act.clone() {
            // No new actor but the subject already had a chain — carry it through.
            claims = claims.with_act(existing);
        }
        // Preserve any may_act the subject carried (it pre-authorises a
        // future actor) — but only if it still makes sense. For Phase 3
        // we carry it through verbatim.
        if let Some(ma) = &subject.may_act {
            claims = claims.with_may_act(MayAct {
                sub: ma.sub.clone(),
                iss: ma.iss.clone(),
            });
        }

        let jti = claims.jti.clone();
        let expires_in = claims.exp.saturating_sub(claims.iat);
        let access_token = self.signer.sign(&claims).await?;

        let resp = ExchangeResponse {
            access_token,
            issued_token_type: JWT_TOKEN_TYPE.to_string(),
            token_type: "Bearer".to_string(),
            expires_in,
            scope: issued_scope,
        };

        // ── 11. cache the response under the idempotency key ────────
        let body = serde_json::to_vec(&resp).map_err(CoreError::Serde)?;
        self.idempotency
            .put(
                key,
                aim_core::CachedResponse { status: 200, body },
                IDEMPOTENCY_TTL,
            )
            .await?;

        // ── 12. audit event (Vector → ClickHouse) ───────────────────
        info!(
            event = "aim.token.exchanged",
            subject_id = %subject.id,
            subject_realm = ?subject.realm,
            actor_id = actor.as_ref().map(|a| a.id.as_str()),
            audience = ?req.audience,
            resource = req.resource.as_deref(),
            jti = %jti,
            depth = prospective_depth,
            scope = resp.scope.as_deref(),
            "token exchanged"
        );

        Ok((resp, true, Some(subject)))
    }

    /// Exchange a token and emit one `ptyktos.agent_usage.v1`
    /// audit event to the configured sink.
    ///
    /// Behaves identically to [`Self::exchange`] for the wire
    /// response; the only difference is the side-effect of recording
    /// the event when a sink is installed. Failed exchanges do NOT
    /// emit — the audit row is post-success only (denials are
    /// recorded via `telos` decision receipts, not this path).
    ///
    /// # Errors
    /// Same as [`Self::exchange`].
    pub async fn exchange_with_audit(
        &self,
        req: &ExchangeRequest,
        idempotency_key: Option<&str>,
        ctx: &BrokerEventContext,
    ) -> Result<ExchangeResponse, BrokerError> {
        let (resp, fresh, subject) = self.exchange_inner(req, idempotency_key).await?;
        // Audit emission is post-success-only AND fresh-only —
        // cached replays do NOT re-emit (the original emit already
        // happened when the cache was populated). `subject` is
        // `None` on cache hits because the cached response didn't
        // carry it; emission is skipped in that case too.
        if fresh {
            if let Some(subject) = subject {
                self.record_agent_usage(req, &subject, ctx);
            }
        }
        Ok(resp)
    }

    /// Build and emit one [`aim_core::AgentUsageEvent`] for the
    /// just-completed exchange. Failures here are logged and
    /// swallowed — they MUST NOT fail the exchange.
    ///
    /// `subject` is the verified [`ResolvedToken`] — its `realm` and
    /// `sub` flow into the audit row so the row is grounded in
    /// verified claim shape, not in any host-supplied hint.
    fn record_agent_usage(
        &self,
        req: &ExchangeRequest,
        subject: &ResolvedToken,
        ctx: &BrokerEventContext,
    ) {
        let trace_id = ctx
            .trace_id
            .clone()
            .unwrap_or_else(|| "0".repeat(32));
        let span_id = ctx.span_id.clone().unwrap_or_else(|| "0".repeat(16));
        let mut builder = aim_core::AgentUsageEvent::builder()
            .trace_id(trace_id)
            .span_id(span_id)
            .tenant_id(ctx.tenant_id.clone())
            .realm(subject.realm)
            .auth_subject(subject.id.clone())
            .agent_name("aim-broker")
            .client_family("aim-broker")
            .protocol("a2a")
            .transport("http")
            .tool_name(
                ctx.tool_name
                    .clone()
                    .unwrap_or_else(|| "oauth.token-exchange".to_string()),
            )
            .policy_decision(aim_core::PolicyDecision::Allow)
            .status(aim_core::EventStatus::Success)
            .duration_ms(0);
        if let Some(parent) = &ctx.parent_span_id {
            builder = builder.parent_span_id(parent.clone());
        }
        if let Some(server) = &ctx.mcp_server {
            builder = builder.mcp_server(server.clone());
        } else {
            builder = builder.mcp_server("aim");
        }
        // The downstream audience list — joins the audit row to
        // the verification chain.
        if req.audience.is_empty() {
            builder = builder.auth_subject(subject.id.clone());
        } else {
            builder = builder.auth_subject(format!("sub={} aud={}", subject.id, req.audience.first().map(String::as_str).unwrap_or("")));
        }
        match builder.build() {
            Ok(event) => self.audit_sink.record(&event),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "ptyktos: failed to build agent-usage event; audit row dropped"
                );
            }
        }
    }

    /// Verify a token (any trusted issuer) and confirm `expected_audience`
    /// is present in its `aud`. Powers the `POST /verify` convenience
    /// endpoint (the AIM `/verify` contract). Does NOT mint anything;
    /// purely a read.
    ///
    /// # Errors
    /// [`VerifyError`] — signature / expired / not-yet-valid / unknown
    /// issuer / missing claim / unsupported format / audience mismatch.
    pub async fn verify(
        &self,
        token: &str,
        expected_audience: &str,
    ) -> Result<ResolvedToken, VerifyError> {
        let resolved = self.verifier.verify(token).await?;
        if !resolved.aud.iter().any(|a| a == expected_audience) {
            return Err(VerifyError::AudienceMismatch {
                expected: expected_audience.to_string(),
                got: resolved.aud.clone(),
            });
        }
        Ok(resolved)
    }
}

/// The realm that the cross-realm check should treat the subject as
/// belonging to. For a human subject it's the subject's own realm. For
/// an agent subject *with* an act chain, it's the realm of the chain's
/// root (the original human authoriser), determined from that step's
/// `iss` — but the parsed `ActChain` only carries `iss` strings, not
/// realms, and resolving them needs the issuer map. Phase 3 keeps it
/// simple: an agent subject with no chain → `Anonymous` (won't match a
/// realm-mapped audience → rejected); an agent subject *with* a chain
/// → `Agent` (the depth cap + `may_act` are the guards). Human subjects
/// → their own realm.
fn effective_subject_realm(subject: &ResolvedToken) -> Realm {
    match subject.realm {
        Realm::Customer | Realm::Operator => subject.realm,
        Realm::Agent => {
            if subject.act.is_some() {
                Realm::Agent
            } else {
                Realm::Anonymous
            }
        }
        Realm::Anonymous => Realm::Anonymous,
    }
}

/// Attenuate `requested` to a subset of `subject`. Returns the
/// intersection as a space-delimited string, or `None` if the result
/// is empty / both inputs are absent. Per RFC 8693 §5.3:
/// the issued scope MUST be a subset of the subject's; the broker MUST
/// NOT broaden scope; unauthorized requested values are dropped
/// silently.
fn attenuate_scope(requested: Option<&str>, subject: Option<&str>) -> Option<String> {
    match (requested, subject) {
        // No request → echo the subject's scope unchanged.
        (None, s) => s.map(str::to_string),
        // Request but the subject is unscoped → cannot grant anything.
        (Some(_), None) => None,
        (Some(req), Some(sub)) => {
            let allowed: std::collections::HashSet<&str> = sub.split_whitespace().collect();
            let kept: Vec<&str> = req
                .split_whitespace()
                .filter(|s| allowed.contains(s))
                .collect();
            if kept.is_empty() {
                None
            } else {
                Some(kept.join(" "))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mayact::testing::{MockMayActChecker, Outcome};
    use aim_core::{FileKeyStore, InMemoryIdempotency, JwtSigner};
    use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;
    use std::sync::Arc;

    const AIM_ISS: &str = "https://aim.example";
    const LOGTO_ISS: &str = "https://logto.example";
    const KANIDM_ISS: &str = "https://kanidm.example";
    const GATEWAY_AUD: &str = "https://gateway.example";
    const ADMIN_AUD: &str = "https://admin.example"; // operator-realm surface

    /// Build a full rig: one signing key shared by AIM and two
    /// illustrative peer-realm IdPs (the LOGTO_ISS / KANIDM_ISS
    /// constants are just illustrative hostnames — any conformant
    /// OIDC IdP slots in via the same flow at runtime), a verifier
    /// trusting all three issuers, the AIM public PEM (for decoding
    /// composite tokens), and a `Broker`.
    struct Rig {
        broker: Broker,
        /// Sign a token as if issued by `iss`.
        signer: Arc<JwtSigner>,
        aim_pub_pem: String,
        idempotency: Arc<InMemoryIdempotency>,
        _dir: tempfile::TempDir,
    }

    fn build_rig(may_act: Outcome, max_depth: usize) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        std::fs::write(dir.path().join("k.active.pem"), &priv_pem).unwrap();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(store));

        let verifier = Arc::new(InMemoryVerifier::new(vec![
            IssuerConfig::from_ec_pem(AIM_ISS, Realm::Agent, pub_pem.as_bytes()).unwrap(),
            IssuerConfig::from_ec_pem(LOGTO_ISS, Realm::Customer, pub_pem.as_bytes()).unwrap(),
            IssuerConfig::from_ec_pem(KANIDM_ISS, Realm::Operator, pub_pem.as_bytes()).unwrap(),
        ]));

        let idempotency = Arc::new(InMemoryIdempotency::new());
        let config = BrokerConfig::new(AIM_ISS)
            .with_audience_realm(ADMIN_AUD, Realm::Operator)
            .with_max_depth(max_depth);
        let broker = Broker::new(
            signer.clone(),
            verifier,
            idempotency.clone(),
            Arc::new(MockMayActChecker::new(may_act)),
            config,
        );

        Rig {
            broker,
            signer,
            aim_pub_pem: pub_pem,
            idempotency,
            _dir: dir,
        }
    }

    /// Sign a token as if issued by `iss` with the given sub / aud /
    /// optional scope / optional act chain.
    async fn token(
        rig: &Rig,
        iss: &str,
        sub: &str,
        aud: &[&str],
        scope: Option<&str>,
        act: Option<ActChain>,
    ) -> String {
        let mut c = Claims::new(
            iss.to_string(),
            sub.to_string(),
            aud.iter().map(std::string::ToString::to_string).collect(),
            Duration::from_secs(120),
        )
        .unwrap();
        if let Some(s) = scope {
            c = c.with_scope(s);
        }
        if let Some(a) = act {
            c = c.with_act(a);
        }
        rig.signer.sign(&c).await.unwrap()
    }

    fn req(
        subject_token: String,
        actor_token: Option<String>,
        audience: &[&str],
        scope: Option<&str>,
    ) -> ExchangeRequest {
        // actor_token_type is only meaningful when actor_token is Some.
        let actor_token_type = actor_token.as_ref().map(|_| JWT_TOKEN_TYPE.to_string());
        ExchangeRequest {
            grant_type: TOKEN_EXCHANGE_GRANT.to_string(),
            subject_token,
            subject_token_type: JWT_TOKEN_TYPE.to_string(),
            actor_token,
            actor_token_type,
            audience: audience.iter().map(std::string::ToString::to_string).collect(),
            resource: None,
            scope: scope.map(str::to_string),
            requested_token_type: None,
        }
    }

    fn decode_composite(rig: &Rig, jwt: &str, aud: &str) -> Claims {
        let dk = DecodingKey::from_ec_pem(rig.aim_pub_pem.as_bytes()).unwrap();
        let mut v = Validation::new(Algorithm::ES256);
        v.set_audience(&[aud]);
        v.set_issuer(&[AIM_ISS]);
        decode::<Claims>(jwt, &dk, &v).unwrap().claims
    }

    // ── V1: customer human → agent (single-hop) ────────────────────

    #[tokio::test]
    async fn v1_customer_to_agent_single_hop() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], Some("hosting.read hosting.write"), None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let resp = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], Some("hosting.read")), Some("idem-1"))
            .await
            .unwrap();
        assert_eq!(resp.issued_token_type, JWT_TOKEN_TYPE);
        assert_eq!(resp.token_type, "Bearer");
        assert!(resp.expires_in <= 300);
        assert_eq!(resp.scope.as_deref(), Some("hosting.read")); // attenuated

        let c = decode_composite(&rig, &resp.access_token, GATEWAY_AUD);
        assert_eq!(c.sub, "customer:alice"); // top-level subject preserved
        let chain = c.act.unwrap();
        assert_eq!(chain.depth(), 1);
        assert_eq!(chain.current_actor(), "spiffe://x/agent/bot");
        assert_eq!(chain.iss.as_deref(), Some(AIM_ISS));
    }

    // ── V2: operator → agent (single-hop, operator realm) ──────────

    #[tokio::test]
    async fn v2_operator_to_agent_operator_audience_allowed() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, KANIDM_ISS, "operator:bob", &[AIM_ISS], Some("ops.read"), None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        // ADMIN_AUD is operator-realm; operator subject → allowed.
        let resp = rig
            .broker
            .exchange(&req(subj, Some(actor), &[ADMIN_AUD], None), Some("idem-2"))
            .await
            .unwrap();
        let c = decode_composite(&rig, &resp.access_token, ADMIN_AUD);
        assert_eq!(c.sub, "operator:bob");
    }

    // ── V3: customer → agent → agent (two-hop) ─────────────────────

    #[tokio::test]
    async fn v3_two_hop_customer_to_agent_to_agent() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        // First exchange: customer → agent-1 → composite-1.
        let subj1 = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], Some("hosting.read"), None).await;
        let actor1 = token(&rig, AIM_ISS, "spiffe://x/agent/orchestrator", &[AIM_ISS], None, None).await;
        let resp1 = rig
            .broker
            .exchange(&req(subj1, Some(actor1), &[GATEWAY_AUD], None), Some("idem-3a"))
            .await
            .unwrap();
        // Second exchange: composite-1 is the new subject; agent-2 the new actor.
        let actor2 = token(&rig, AIM_ISS, "spiffe://x/agent/tool", &[AIM_ISS], None, None).await;
        let resp2 = rig
            .broker
            .exchange(&req(resp1.access_token, Some(actor2), &[GATEWAY_AUD], None), Some("idem-3b"))
            .await
            .unwrap();
        let c = decode_composite(&rig, &resp2.access_token, GATEWAY_AUD);
        assert_eq!(c.sub, "customer:alice"); // top-level subject still the human
        let chain = c.act.unwrap();
        assert_eq!(chain.depth(), 2);
        assert_eq!(chain.current_actor(), "spiffe://x/agent/tool");
        assert_eq!(chain.root_actor(), "spiffe://x/agent/orchestrator");
    }

    // ── V4: depth cap exceeded ─────────────────────────────────────

    #[tokio::test]
    async fn v4_depth_cap_exceeded() {
        // max_depth = 2. A subject that already has a 2-deep chain +
        // one more actor = 3 → rejected.
        let rig = build_rig(Outcome::Allow, 2);
        let existing = ActChain::leaf_with_iss("spiffe://x/agent/a", AIM_ISS)
            .push_actor("spiffe://x/agent/b", Some(AIM_ISS.into()));
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, Some(existing)).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/c", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("idem-4"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::DepthExceeded { got: 3, max: 2 }));
        assert_eq!(err.oauth_error_code(), "invalid_request");
    }

    // ── V5: cross-realm rejected ───────────────────────────────────

    #[tokio::test]
    async fn v5_cross_realm_customer_to_operator_audience_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        // ADMIN_AUD is operator-realm; customer subject → CrossRealm.
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[ADMIN_AUD], None), Some("idem-5"))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            BrokerError::CrossRealm {
                subject_realm: Realm::Customer,
                audience_realm: Realm::Operator
            }
        ));
        assert_eq!(err.oauth_error_code(), "invalid_target");
    }

    // ── behaviour: audience required ───────────────────────────────

    #[tokio::test]
    async fn audience_required() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[], None), Some("idem-6"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::AudienceRequired));
    }

    // ── behaviour: idempotency key required ────────────────────────

    #[tokio::test]
    async fn idempotency_key_required() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), None)
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::IdempotencyKeyRequired));
    }

    // ── behaviour: idempotency cached on replay ────────────────────

    #[tokio::test]
    async fn idempotency_cached_on_replay() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let r = req(subj, Some(actor), &[GATEWAY_AUD], None);
        let first = rig.broker.exchange(&r, Some("idem-replay")).await.unwrap();
        // Re-run with the SAME key — must return the cached response
        // verbatim (same access_token), not mint a fresh one.
        let second = rig.broker.exchange(&r, Some("idem-replay")).await.unwrap();
        assert_eq!(first, second);
    }

    // ── behaviour: wrong grant_type ────────────────────────────────

    #[tokio::test]
    async fn wrong_grant_type_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let mut r = req(subj, None, &[GATEWAY_AUD], None);
        r.grant_type = "authorization_code".to_string();
        let err = rig.broker.exchange(&r, Some("idem-7")).await.unwrap_err();
        assert!(matches!(err, BrokerError::UnsupportedGrantType));
    }

    // ── behaviour: non-jwt requested_token_type ────────────────────

    #[tokio::test]
    async fn non_jwt_requested_token_type_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let mut r = req(subj, None, &[GATEWAY_AUD], None);
        r.requested_token_type = Some("urn:ietf:params:oauth:token-type:access_token".to_string());
        let err = rig.broker.exchange(&r, Some("idem-8")).await.unwrap_err();
        assert!(matches!(err, BrokerError::UnsupportedRequestedTokenType));
    }

    // ── behaviour: malformed actor_token (wrong realm) ─────────────

    #[tokio::test]
    async fn actor_token_wrong_realm_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        // An actor token that's a CUSTOMER token, not an agent token.
        let bad_actor = token(&rig, LOGTO_ISS, "customer:eve", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(bad_actor), &[GATEWAY_AUD], None), Some("idem-9"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::ActorToken(_)));
        assert_eq!(err.oauth_error_code(), "invalid_grant");
    }

    // ── behaviour: actor_token non-spiffe sub ──────────────────────

    #[tokio::test]
    async fn actor_token_non_spiffe_sub_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        // Agent-realm token but with a non-spiffe sub.
        let bad_actor = token(&rig, AIM_ISS, "not-a-spiffe-uri", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(bad_actor), &[GATEWAY_AUD], None), Some("idem-10"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::ActorToken(_)));
    }

    // ── behaviour: actor_token jti replay ──────────────────────────

    #[tokio::test]
    async fn actor_token_jti_replay_rejected() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj1 = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        // Build an actor token and reuse it (same jti) twice.
        let mut actor_claims = Claims::new(
            AIM_ISS.to_string(),
            "spiffe://x/agent/bot".to_string(),
            vec![AIM_ISS.to_string()],
            Duration::from_secs(120),
        )
        .unwrap()
        .with_jti("fixed-actor-jti");
        let _ = &mut actor_claims;
        let actor = rig.signer.sign(&actor_claims).await.unwrap();
        // First exchange: ok.
        rig.broker
            .exchange(&req(subj1, Some(actor.clone()), &[GATEWAY_AUD], None), Some("idem-11a"))
            .await
            .unwrap();
        // Second exchange, fresh subject, SAME actor token (same jti) → replay.
        let subj2 = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj2, Some(actor), &[GATEWAY_AUD], None), Some("idem-11b"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::ActorReplay));
    }

    // ── behaviour: scope attenuation drops unauthorized values ─────

    #[tokio::test]
    async fn scope_attenuation_drops_unauthorized() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], Some("hosting.read hosting.write"), None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        // Request includes a scope the subject doesn't have → dropped.
        let resp = rig
            .broker
            .exchange(
                &req(subj, Some(actor), &[GATEWAY_AUD], Some("hosting.read hosting.delete")),
                Some("idem-12"),
            )
            .await
            .unwrap();
        assert_eq!(resp.scope.as_deref(), Some("hosting.read"));
        let c = decode_composite(&rig, &resp.access_token, GATEWAY_AUD);
        assert_eq!(c.scope.as_deref(), Some("hosting.read"));
    }

    // ── behaviour: scope echoed when no request ────────────────────

    #[tokio::test]
    async fn scope_echoed_when_not_requested() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], Some("hosting.read"), None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let resp = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("idem-13"))
            .await
            .unwrap();
        assert_eq!(resp.scope.as_deref(), Some("hosting.read"));
    }

    // ── behaviour: may_act denied ──────────────────────────────────

    #[tokio::test]
    async fn may_act_denied_maps_to_invalid_grant() {
        let rig = build_rig(Outcome::Deny, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("idem-14"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::MayActDenied));
        assert_eq!(err.oauth_error_code(), "invalid_grant");
    }

    // ── behaviour: may_act unavailable ─────────────────────────────

    #[tokio::test]
    async fn may_act_unavailable_maps_to_temporarily_unavailable() {
        let rig = build_rig(Outcome::Unavailable("spicedb down".into()), DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let err = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("idem-15"))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerError::MayActUnavailable(_)));
        assert_eq!(err.oauth_error_code(), "temporarily_unavailable");
        assert_eq!(err.http_status(), 503);
    }

    // ── behaviour: actor_token required for agent-realm audience ───

    #[tokio::test]
    async fn actor_token_required_for_agent_realm_audience() {
        // Map GATEWAY_AUD to Agent realm so actor_token becomes mandatory.
        let dir = tempfile::tempdir().unwrap();
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        std::fs::write(
            dir.path().join("k.active.pem"),
            sk.to_pkcs8_pem(LineEnding::LF).unwrap(),
        )
        .unwrap();
        let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = Arc::new(JwtSigner::new(store));
        let verifier = Arc::new(InMemoryVerifier::new(vec![
            IssuerConfig::from_ec_pem(LOGTO_ISS, Realm::Customer, pub_pem.as_bytes()).unwrap(),
            IssuerConfig::from_ec_pem(AIM_ISS, Realm::Agent, pub_pem.as_bytes()).unwrap(),
        ]));
        let config = BrokerConfig::new(AIM_ISS).with_audience_realm(GATEWAY_AUD, Realm::Agent);
        let broker = Broker::new(
            signer.clone(),
            verifier,
            Arc::new(InMemoryIdempotency::new()),
            Arc::new(AllowAllMayActChecker),
            config,
        );
        let mut subj_claims = Claims::new(
            LOGTO_ISS.to_string(),
            "customer:alice".to_string(),
            vec![AIM_ISS.to_string()],
            Duration::from_secs(120),
        )
        .unwrap();
        let _ = &mut subj_claims;
        let subj = signer.sign(&subj_claims).await.unwrap();
        let r = ExchangeRequest {
            grant_type: TOKEN_EXCHANGE_GRANT.to_string(),
            subject_token: subj,
            subject_token_type: JWT_TOKEN_TYPE.to_string(),
            actor_token: None, // missing!
            actor_token_type: None,
            audience: vec![GATEWAY_AUD.to_string()],
            resource: None,
            scope: None,
            requested_token_type: None,
        };
        let err = broker.exchange(&r, Some("idem-16")).await.unwrap_err();
        assert!(matches!(err, BrokerError::ActorTokenRequired));
    }

    // ── behaviour: generic resource audience allows any subject realm ──

    #[tokio::test]
    async fn generic_audience_allows_operator_subject() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        // GATEWAY_AUD is NOT in the audience_realms map → generic. An
        // operator subject is fine.
        let subj = token(&rig, KANIDM_ISS, "operator:bob", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let resp = rig
            .broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("idem-17"))
            .await
            .unwrap();
        let c = decode_composite(&rig, &resp.access_token, GATEWAY_AUD);
        assert_eq!(c.sub, "operator:bob");
    }

    // ── unit: attenuate_scope ──────────────────────────────────────

    #[test]
    fn attenuate_none_request_echoes_subject() {
        assert_eq!(attenuate_scope(None, Some("a b")), Some("a b".to_string()));
        assert_eq!(attenuate_scope(None, None), None);
    }

    #[test]
    fn attenuate_request_against_unscoped_subject_yields_none() {
        assert_eq!(attenuate_scope(Some("a"), None), None);
    }

    #[test]
    fn attenuate_intersects() {
        assert_eq!(
            attenuate_scope(Some("a c"), Some("a b")),
            Some("a".to_string())
        );
        assert_eq!(attenuate_scope(Some("x y"), Some("a b")), None);
        assert_eq!(
            attenuate_scope(Some("b a"), Some("a b c")),
            Some("b a".to_string())
        );
    }

    // ── idempotency cached value used even with a different request ──
    // (the key, not the request body, is the cache key — RFC-aligned)

    #[tokio::test]
    async fn idempotency_key_is_authoritative_over_body() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj1 = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor1 = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        let r1 = req(subj1, Some(actor1), &[GATEWAY_AUD], None);
        let first = rig.broker.exchange(&r1, Some("shared-key")).await.unwrap();

        // A *different* request body, same idempotency key → returns
        // the cached (first) response, ignoring the new body.
        let subj2 = token(&rig, KANIDM_ISS, "operator:bob", &[AIM_ISS], None, None).await;
        let actor2 = token(&rig, AIM_ISS, "spiffe://x/agent/other", &[AIM_ISS], None, None).await;
        let r2 = req(subj2, Some(actor2), &[GATEWAY_AUD], None);
        let second = rig.broker.exchange(&r2, Some("shared-key")).await.unwrap();
        assert_eq!(first, second);
        // The cached token still says alice, not bob.
        let c = decode_composite(&rig, &second.access_token, GATEWAY_AUD);
        assert_eq!(c.sub, "customer:alice");
    }

    // touch the idempotency handle so the field isn't dead in non-test builds
    #[tokio::test]
    async fn idempotency_store_records_the_key() {
        let rig = build_rig(Outcome::Allow, DEFAULT_MAX_DEPTH);
        let subj = token(&rig, LOGTO_ISS, "customer:alice", &[AIM_ISS], None, None).await;
        let actor = token(&rig, AIM_ISS, "spiffe://x/agent/bot", &[AIM_ISS], None, None).await;
        rig.broker
            .exchange(&req(subj, Some(actor), &[GATEWAY_AUD], None), Some("recorded-key"))
            .await
            .unwrap();
        // The store now has at least the response entry + the actor jti entry.
        assert!(rig.idempotency.len().await >= 1);
    }
}

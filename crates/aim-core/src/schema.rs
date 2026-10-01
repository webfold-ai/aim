//! `ptyktos.agent_usage.v1` — the canonical Ptyktos agent-usage
//! audit event.
//!
//! Lives in `aim-core` (no I/O, no external deps beyond
//! `serde`/`serde_json`/`sha2`) so every Ptyktos crate that emits
//! or consumes the event reuses the same wire shape:
//!
//! - `conduit::hooks::fire_*` — emits one row per federated tool call
//! - `aim-broker::Broker::exchange` — emits one row per token exchange
//! - `ptyktos-mcp-sdk` — emits one row per hosted-MCP tool invocation
//! - `memoryfold::audit` / `memoryfold::audit_ch` — sinks the rows
//! - `caretakerd` — indexes one HMAC-sealed event per row
//! - `syndesi Void` TUI — folds the rows into the "Agent Usage" panel
//!
//! Schema id is `ptyktos.agent_usage.v1`. Future versions MUST be
//! additive (new fields, never renamed) or use a new schema id.
//!
//! See `~/projects/ptyktos/drafts/agent-observability-stack/README.md`
//! Section 4 for the schema definition and Section 6.7 for the
//! bounded-cardinality label set.

use crate::{CallerIdentity, Claims, Realm};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Schema id. Bumped when the row shape changes incompatibly. The
/// string is the discriminator the audit dashboard uses to render
/// the row.
pub const AGENT_USAGE_SCHEMA_V1: &str = "ptyktos.agent_usage.v1";

/// Closed enum of event outcomes. Bounded cardinality (the bounded
/// label set from the plan, Section 3.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EventStatus {
    Success,
    Error,
    #[default]
    Pending,
    Denied,
    ApprovalRequired,
    ApprovalRejected,
    Abandoned,
}

impl EventStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Pending => "pending",
            Self::Denied => "denied",
            Self::ApprovalRequired => "approval_required",
            Self::ApprovalRejected => "approval_rejected",
            Self::Abandoned => "abandoned",
        }
    }
}

/// Closed enum of policy decisions. Same cardinality discipline as
/// `EventStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PolicyDecision {
    Allow,
    Deny,
    #[default]
    Unspecified,
    ApprovalRequired,
    ApprovalRejected,
}

impl PolicyDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Unspecified => "unspecified",
            Self::ApprovalRequired => "approval_required",
            Self::ApprovalRejected => "approval_rejected",
        }
    }
}

/// One argument key in an MCP tool call's args object. Captured for
/// the audit row's `argument_keys` field — NEVER the raw value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArgumentKey(pub String);

impl ArgumentKey {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ArgumentKey {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

/// One downstream child call under an agent-usage event. Same
/// `trace_id`; the OTel span tree mirrors this list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownstreamCall {
    /// `http`, `db.query`, `queue`, `connector.<name>`. Bounded by
    /// the operator's classifier config; not constrained by this enum.
    pub kind: String,
    /// The destination (URL, table, queue name, etc.). PII-redacted
    /// by `ptyktos-redact` before emission.
    pub target: String,
    pub duration_ms: u32,
    /// Optional HTTP status / DB error code / queue ack. The wire
    /// shape is a small string for cardinality control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

impl DownstreamCall {
    #[must_use]
    pub fn new(kind: impl Into<String>, target: impl Into<String>, duration_ms: u32) -> Self {
        Self {
            kind: kind.into(),
            target: target.into(),
            duration_ms,
            status: None,
        }
    }

    #[must_use]
    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = Some(status.into());
        self
    }
}

/// Errors emitted while constructing an [`AgentUsageEvent`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EventError {
    /// `timestamp_unix_ms` is in the future beyond the
    /// `MAX_CLOCK_SKEW_SECONDS` tolerance.
    #[error("timestamp_unix_ms out of range: {0}")]
    TimestampOutOfRange(u64),
    /// `tool_name` MUST be non-empty.
    #[error("tool_name must be non-empty")]
    EmptyToolName,
    /// `trace_id` MUST be a 32-char lowercase hex string.
    #[error("trace_id must be 32 lowercase hex chars")]
    InvalidTraceId,
    /// `span_id` MUST be a 16-char lowercase hex string.
    #[error("span_id must be 16 lowercase hex chars")]
    InvalidSpanId,
}

const MAX_CLOCK_SKEW_SECONDS: u64 = 60;

/// The canonical Ptyktos agent-usage event.
///
/// Construct via [`AgentUsageEvent::builder`] (fluent) or
/// [`AgentUsageEvent::from_caller`] (convenience from a verified
/// [`CallerIdentity`]).
///
/// The struct serialises as `ptyktos.agent_usage.v1` — never strip
/// the `schema` field; downstream sinks depend on it for routing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AgentUsageEvent {
    pub schema: String,
    pub timestamp_unix_ms: u64,
    pub trace_id: String,
    pub span_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_span_id: Option<String>,
    pub tenant_id: String,
    pub realm: Realm,
    pub actor_type: ActorType,
    pub agent_name: String,
    pub agent_version: Option<String>,
    pub client_family: String,
    pub auth_subject: String,
    pub protocol: String,
    pub transport: String,
    pub mcp_server: String,
    pub tool_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_schema_version: Option<String>,
    /// `sha256:<base64url>` of the args' canonical form. NEVER the
    /// raw args — `argument_keys` records which keys were present.
    pub request_shape_hash: String,
    pub argument_keys: Vec<ArgumentKey>,
    pub argument_bytes: u32,
    pub policy_decision: PolicyDecision,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_outcome: Option<String>,
    pub status: EventStatus,
    pub duration_ms: u32,
    pub result_bytes: u32,
    pub retry_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_class: Option<String>,
    pub downstream: Vec<DownstreamCall>,
}

/// Actor types — the audit row's first-class distinction per
/// the Ptyktos plan (Section 4). Human users and AI agents are
/// separate kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ActorType {
    Agent,
    User,
    Service,
    #[default]
    Unknown,
}

impl ActorType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::User => "user",
            Self::Service => "service",
            Self::Unknown => "unknown",
        }
    }
}

impl AgentUsageEvent {
    /// Start building an event. The builder enforces schema-version,
    /// trace-id, span-id, and tool-name invariants at construction
    /// time.
    #[must_use]
    pub fn builder() -> AgentUsageEventBuilder {
        AgentUsageEventBuilder::default()
    }

    /// Build from a verified [`CallerIdentity`]. Convenience for the
    /// most-common call site (`conduit::hooks::fire_after`).
    #[must_use]
    pub fn from_caller(
        caller: &CallerIdentity,
        trace_id: impl Into<String>,
        span_id: impl Into<String>,
        tenant_id: impl Into<String>,
        mcp_server: impl Into<String>,
        tool_name: impl Into<String>,
    ) -> Self {
        let mut b = Self::builder()
            .trace_id(trace_id)
            .span_id(span_id)
            .tenant_id(tenant_id)
            .mcp_server(mcp_server)
            .tool_name(tool_name)
            .auth_subject(caller.subject().to_string())
            .realm(caller.realm())
            .agent_name(caller.client_family.canonical_str().to_string())
            .client_family(caller.client_family.canonical_str().to_string())
            .protocol(caller.protocol.as_str().to_string())
            .transport(caller.transport.as_str().to_string());
        if let Some(v) = &caller.client_version {
            b = b.agent_version(v.clone());
        }
        b.build().expect("from_caller builds with valid inputs")
    }

    /// Build from raw AIM [`Claims`] (no transport hints — defaults).
    #[must_use]
    pub fn from_claims(
        claims: &Claims,
        trace_id: impl Into<String>,
        span_id: impl Into<String>,
        tenant_id: impl Into<String>,
        mcp_server: impl Into<String>,
        tool_name: impl Into<String>,
    ) -> Self {
        let caller = crate::CallerIdentity::new(claims.clone());
        Self::from_caller(
            &caller,
            trace_id,
            span_id,
            tenant_id,
            mcp_server,
            tool_name,
        )
    }
}

/// Fluent builder. Validates invariants at [`Self::build`].
#[derive(Clone, Debug, Default)]
pub struct AgentUsageEventBuilder {
    inner: AgentUsageEvent,
}

impl AgentUsageEventBuilder {
    #[must_use]
    pub fn schema(mut self, schema: impl Into<String>) -> Self {
        self.inner.schema = schema.into();
        self
    }

    #[must_use]
    pub fn timestamp_unix_ms(mut self, ts: u64) -> Self {
        self.inner.timestamp_unix_ms = ts;
        self
    }

    pub fn trace_id(mut self, id: impl Into<String>) -> Self {
        self.inner.trace_id = id.into();
        self
    }

    pub fn span_id(mut self, id: impl Into<String>) -> Self {
        self.inner.span_id = id.into();
        self
    }

    #[must_use]
    pub fn parent_span_id(mut self, id: impl Into<String>) -> Self {
        self.inner.parent_span_id = Some(id.into());
        self
    }

    pub fn tenant_id(mut self, id: impl Into<String>) -> Self {
        self.inner.tenant_id = id.into();
        self
    }

    #[must_use]
    pub fn realm(mut self, r: Realm) -> Self {
        self.inner.realm = r;
        self
    }

    #[must_use]
    pub fn actor_type(mut self, t: ActorType) -> Self {
        self.inner.actor_type = t;
        self
    }

    pub fn agent_name(mut self, n: impl Into<String>) -> Self {
        self.inner.agent_name = n.into();
        self
    }

    #[must_use]
    pub fn agent_version(mut self, v: impl Into<String>) -> Self {
        self.inner.agent_version = Some(v.into());
        self
    }

    pub fn client_family(mut self, f: impl Into<String>) -> Self {
        self.inner.client_family = f.into();
        self
    }

    pub fn auth_subject(mut self, s: impl Into<String>) -> Self {
        self.inner.auth_subject = s.into();
        self
    }

    pub fn protocol(mut self, p: impl Into<String>) -> Self {
        self.inner.protocol = p.into();
        self
    }

    pub fn transport(mut self, t: impl Into<String>) -> Self {
        self.inner.transport = t.into();
        self
    }

    pub fn mcp_server(mut self, s: impl Into<String>) -> Self {
        self.inner.mcp_server = s.into();
        self
    }

    pub fn tool_name(mut self, n: impl Into<String>) -> Self {
        self.inner.tool_name = n.into();
        self
    }

    #[must_use]
    pub fn tool_schema_version(mut self, v: impl Into<String>) -> Self {
        self.inner.tool_schema_version = Some(v.into());
        self
    }

    #[must_use]
    pub fn request_shape_hash(mut self, h: impl Into<String>) -> Self {
        self.inner.request_shape_hash = h.into();
        self
    }

    #[must_use]
    pub fn argument_keys(mut self, keys: Vec<ArgumentKey>) -> Self {
        self.inner.argument_keys = keys;
        self
    }

    #[must_use]
    pub fn argument_bytes(mut self, b: u32) -> Self {
        self.inner.argument_bytes = b;
        self
    }

    #[must_use]
    pub fn policy_decision(mut self, d: PolicyDecision) -> Self {
        self.inner.policy_decision = d;
        self
    }

    #[must_use]
    pub fn approval_required(mut self, required: bool) -> Self {
        self.inner.approval_required = Some(required);
        self
    }

    #[must_use]
    pub fn approval_outcome(mut self, outcome: impl Into<String>) -> Self {
        self.inner.approval_outcome = Some(outcome.into());
        self
    }

    #[must_use]
    pub fn status(mut self, s: EventStatus) -> Self {
        self.inner.status = s;
        self
    }

    #[must_use]
    pub fn duration_ms(mut self, ms: u32) -> Self {
        self.inner.duration_ms = ms;
        self
    }

    #[must_use]
    pub fn result_bytes(mut self, b: u32) -> Self {
        self.inner.result_bytes = b;
        self
    }

    #[must_use]
    pub fn retry_count(mut self, n: u32) -> Self {
        self.inner.retry_count = n;
        self
    }

    #[must_use]
    pub fn error_class(mut self, c: impl Into<String>) -> Self {
        self.inner.error_class = Some(c.into());
        self
    }

    #[must_use]
    pub fn downstream(mut self, calls: Vec<DownstreamCall>) -> Self {
        self.inner.downstream = calls;
        self
    }

    /// Finalise. Auto-fills `timestamp_unix_ms` if not set, enforces
    /// schema-version + invariants.
    ///
    /// # Errors
    /// See [`EventError`].
    pub fn build(mut self) -> Result<AgentUsageEvent, EventError> {
        if self.inner.schema.is_empty() {
            self.inner.schema = AGENT_USAGE_SCHEMA_V1.to_string();
        }
        if self.inner.timestamp_unix_ms == 0 {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            self.inner.timestamp_unix_ms = now;
        } else {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let skew = self.inner.timestamp_unix_ms / 1000;
            if skew > now + MAX_CLOCK_SKEW_SECONDS {
                return Err(EventError::TimestampOutOfRange(skew));
            }
        }
        if !is_valid_trace_id(&self.inner.trace_id) {
            return Err(EventError::InvalidTraceId);
        }
        if !is_valid_span_id(&self.inner.span_id) {
            return Err(EventError::InvalidSpanId);
        }
        if self.inner.tool_name.is_empty() {
            return Err(EventError::EmptyToolName);
        }
        if self.inner.actor_type == ActorType::default() && !self.inner.agent_name.is_empty() {
            // Default the actor type to Agent when an agent_name is
            // set but the caller didn't pick one — saves the most
            // common foot-gun.
            self.inner.actor_type = ActorType::Agent;
        }
        Ok(self.inner)
    }
}

fn is_valid_trace_id(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn is_valid_span_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Compute `request_shape_hash` from a canonical-JSON bytes slice.
/// The audit-row format is `sha256:<base64url-no-pad>` — see the
/// `ptyktos.agent_usage.v1` schema definition.
#[must_use]
pub fn shape_hash_from_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    format!("sha256:{}", URL_SAFE_NO_PAD.encode(digest))
}

/// Compute `request_shape_hash` from a `serde_json::Value`. Canonical
/// form = `serde_json::to_vec` of the value (no key reordering —
/// callers must sort keys before this call when order is significant).
#[must_use]
pub fn shape_hash_from_value(v: &serde_json::Value) -> String {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    shape_hash_from_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Claims;
    use std::time::Duration;

    fn sample_caller() -> CallerIdentity {
        let claims = Claims::new(
            "https://aim.example",
            "spiffe://example/agent/abc",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        CallerIdentity::new(claims)
    }

    #[test]
    fn builder_round_trip() {
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .client_family("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(EventStatus::Success)
            .duration_ms(284)
            .build()
            .unwrap();
        assert_eq!(event.schema, AGENT_USAGE_SCHEMA_V1);
        assert_eq!(event.status, EventStatus::Success);
        assert!(event.timestamp_unix_ms > 0);
        // Default actor_type is Agent because agent_name is set.
        assert_eq!(event.actor_type, ActorType::Agent);
    }

    #[test]
    fn builder_rejects_empty_tool_name() {
        let result = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tool_name("")
            .build();
        assert_eq!(result, Err(EventError::EmptyToolName));
    }

    #[test]
    fn builder_rejects_invalid_trace_id() {
        let result = AgentUsageEvent::builder()
            .trace_id("not-hex")
            .span_id("b7ad6b7169203331")
            .tool_name("create_incident")
            .build();
        assert_eq!(result, Err(EventError::InvalidTraceId));
    }

    #[test]
    fn builder_rejects_uppercase_trace_id() {
        let result = AgentUsageEvent::builder()
            .trace_id("0AF7651916CD43DD8448EB211C80319C")
            .span_id("b7ad6b7169203331")
            .tool_name("create_incident")
            .build();
        assert_eq!(result, Err(EventError::InvalidTraceId));
    }

    #[test]
    fn builder_rejects_invalid_span_id() {
        let result = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("nope")
            .tool_name("create_incident")
            .build();
        assert_eq!(result, Err(EventError::InvalidSpanId));
    }

    #[test]
    fn from_caller_populates_identity_fields() {
        let caller = sample_caller();
        let event = AgentUsageEvent::from_caller(
            &caller,
            "0af7651916cd43dd8448eb211c80319c",
            "b7ad6b7169203331",
            "customer_123",
            "ptyktos-webfold",
            "create_incident",
        );
        assert_eq!(event.realm, Realm::Agent);
        assert_eq!(event.auth_subject, "spiffe://example/agent/abc");
        assert_eq!(event.protocol, "mcp");
        assert_eq!(event.transport, "streamable-http");
    }

    #[test]
    fn from_claims_equivalent_to_from_caller() {
        let caller = sample_caller();
        let via_caller = AgentUsageEvent::from_caller(
            &caller,
            "0af7651916cd43dd8448eb211c80319c",
            "b7ad6b7169203331",
            "customer_123",
            "ptyktos-webfold",
            "create_incident",
        );
        let via_claims = AgentUsageEvent::from_claims(
            &caller.claims,
            "0af7651916cd43dd8448eb211c80319c",
            "b7ad6b7169203331",
            "customer_123",
            "ptyktos-webfold",
            "create_incident",
        );
        assert_eq!(via_caller.realm, via_claims.realm);
        assert_eq!(via_caller.auth_subject, via_claims.auth_subject);
    }

    #[test]
    fn shape_hash_stable() {
        let v = serde_json::json!({"title": "incident", "severity": "high"});
        let h1 = shape_hash_from_value(&v);
        let h2 = shape_hash_from_value(&v);
        assert_eq!(h1, h2);
        assert!(h1.starts_with("sha256:"));
    }

    #[test]
    fn shape_hash_distinguishes_keys() {
        let a = shape_hash_from_value(&serde_json::json!({"a": 1}));
        let b = shape_hash_from_value(&serde_json::json!({"b": 1}));
        assert_ne!(a, b);
    }

    #[test]
    fn json_round_trip_preserves_optional_fields() {
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .error_class("policy_denied")
            .status(EventStatus::Denied)
            .policy_decision(PolicyDecision::Deny)
            .build()
            .unwrap();
        let json = serde_json::to_string(&event).unwrap();
        let parsed: AgentUsageEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(event, parsed);
    }

    #[test]
    fn downstream_calls_round_trip() {
        let calls = vec![
            DownstreamCall::new("http", "ptyktos-api/v1/incidents", 210).with_status("201"),
            DownstreamCall::new("db.query", "incidents.insert", 14),
        ];
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .downstream(calls.clone())
            .build()
            .unwrap();
        assert_eq!(event.downstream.len(), 2);
        let json = serde_json::to_string(&event).unwrap();
        let parsed: AgentUsageEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.downstream, calls);
    }
}

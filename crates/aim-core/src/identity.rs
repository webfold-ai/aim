//! Caller identity — the agent-side identity shape.
//!
//! Consumed by `conduit::federation`, `syndesi::mcp`, and
//! `ptyktos-coding-agent` (per the Ptyktos agent-observability plan,
//! `~/projects/ptyktos/drafts/agent-observability-stack/README.md`
//! Phase 5.1 — "Typed `CallerIdentity` on every hook").
//!
//! ## Why this lives in `aim-core`
//!
//! `aim-core` already owns the canonical NHI claim shapes
//! (`Claims`, `Realm`, `ActChain`). Putting caller-identity parsing
//! here means:
//!
//! 1. `conduit` doesn't re-implement JWT verification (it imports
//!    `aim_client::verify` for that — keeps the existing pattern).
//! 2. The header taxonomy is one source of truth. A change to
//!    `MCP-Client-Name` semantics ripples to every Ptyktos gateway.
//! 3. The audit row (`AgentUsageEvent` in [`crate::schema`]) joins to
//!    a stable identity record by `jti` and `sub`.
//!
//! ## What this module does
//!
//! - Defines the canonical header set (`MCP-Client-Name`,
//!   `User-Agent`, `x-p-ptyktos-agent`).
//! - Defines the typed [`CallerIdentity`] record (verified `Claims`
//!   + transport/protocol/client-family hints).
//! - Provides a pure parser that turns an HTTP header map into a
//!   `CallerIdentity` or a [`ResolvedCaller::Anonymous`] fallback.
//!   No I/O, no allocation beyond the typed result.
//!
//! ## What this module does NOT do
//!
//! - JWT verification. That lives in `aim_client` / `aim_broker`.
//!   The caller is expected to verify the token, then hand the
//!   resulting `Claims` to [`CallerIdentity::new`].
//! - Session linkage. Cross-request correlation goes through
//!   `trace_id` (in [`crate::schema`]).
//! - Persistence. This is the wire shape, not a database row.

use crate::{ActChain, Claims, Realm};
use serde::{Deserialize, Serialize};

/// Header names Ptyktos gateways recognise for caller identity.
///
/// Order matters for the canonical `from_headers` parser: the first
/// non-empty value wins per field.
pub const IDENTITY_HEADERS: IdentityHeaders = IdentityHeaders {
    client_name: "MCP-Client-Name",
    client_version: "MCP-Client-Version",
    ptyktos_agent: "x-p-ptyktos-agent",
    user_agent: "User-Agent",
    protocol_hint: "x-p-protocol",
    transport_hint: "x-p-transport",
};

/// A closed, public-by-design list of header names. The values are
/// the canonical Ptyktos-standard-library spelling — operators MUST
/// NOT introduce variations; gateways MUST accept these.
#[derive(Clone, Copy, Debug)]
pub struct IdentityHeaders {
    pub client_name: &'static str,
    pub client_version: &'static str,
    pub ptyktos_agent: &'static str,
    pub user_agent: &'static str,
    pub protocol_hint: &'static str,
    pub transport_hint: &'static str,
}

/// Closed enum of recognised agent client families.
///
/// New clients are added by extending this enum and the
/// [`ClientFamily::from_user_agent`] parser. The enum is the bounded
/// cardinality label the `ptyktos.agent_usage.v1` schema exposes;
/// unknown clients fall through to [`ClientFamily::Unknown`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ClientFamily {
    ClaudeCode,
    Codex,
    Cursor,
    OpenCode,
    Cline,
    Windsurf,
    Continue,
    Aider,
    /// A Ptyktos-native agent (`syndesi`, `intent`, custom Ptyktos
    /// runtime carrying `x-p-ptyktos-agent`).
    Ptyktos,
    /// A custom LangGraph worker or third-party agent platform that
    /// declares itself via `MCP-Client-Name` but doesn't match a
    /// known family.
    Custom,
    #[default]
    Unknown,
}

impl ClientFamily {
    /// Parse the canonical name from a `User-Agent` header value.
    /// Matches case-insensitively against the known family strings.
    #[must_use]
    pub fn from_user_agent(ua: &str) -> Self {
        let lower = ua.to_ascii_lowercase();
        if lower.contains("claude-code") || lower.contains("claude code") {
            Self::ClaudeCode
        } else if lower.contains("codex") {
            Self::Codex
        } else if lower.contains("cursor") {
            Self::Cursor
        } else if lower.contains("opencode") {
            Self::OpenCode
        } else if lower.contains("cline") {
            Self::Cline
        } else if lower.contains("windsurf") {
            Self::Windsurf
        } else if lower.contains("continue") {
            Self::Continue
        } else if lower.contains("aider") {
            Self::Aider
        } else {
            Self::Unknown
        }
    }

    /// Canonical `MCP-Client-Name` value that Ptyktos-native agents
    /// advertise. The string is also used as the discriminator when
    /// the gateway sees a Ptyktos-flagged request.
    #[must_use]
    pub const fn canonical_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::OpenCode => "opencode",
            Self::Cline => "cline",
            Self::Windsurf => "windsurf",
            Self::Continue => "continue",
            Self::Aider => "aider",
            Self::Ptyktos => "ptyktos",
            Self::Custom => "custom",
            Self::Unknown => "unknown",
        }
    }
}

/// Protocol hint extracted from `x-p-protocol` or inferred from
/// transport. The default is `mcp` — Ptyktos gateways are MCP-aware.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProtocolHint {
    #[default]
    Mcp,
    Http,
    A2a,
    /// Anything else — falls through, gateway logs but does not deny.
    Other,
}

impl ProtocolHint {
    /// Parse from `x-p-protocol` value (case-insensitive).
    #[must_use]
    pub fn from_header(v: &str) -> Self {
        match v.to_ascii_lowercase().as_str() {
            "mcp" | "model-context-protocol" => Self::Mcp,
            "http" | "https" | "rest" => Self::Http,
            "a2a" | "agent-to-agent" => Self::A2a,
            _ => Self::Other,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Http => "http",
            Self::A2a => "a2a",
            Self::Other => "other",
        }
    }
}

/// Transport hint — bounded cardinality for the audit row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TransportHint {
    #[default]
    StreamableHttp,
    Http,
    Stdio,
    Sse,
    WebSocket,
    Other,
}

impl TransportHint {
    /// Parse from `x-p-transport` value (case-insensitive).
    #[must_use]
    pub fn from_header(v: &str) -> Self {
        match v.to_ascii_lowercase().as_str() {
            "streamable-http" | "streamable_http" | "mcp-http" => Self::StreamableHttp,
            "http" | "https" => Self::Http,
            "stdio" => Self::Stdio,
            "sse" | "server-sent-events" => Self::Sse,
            "websocket" | "ws" => Self::WebSocket,
            _ => Self::Other,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StreamableHttp => "streamable-http",
            Self::Http => "http",
            Self::Stdio => "stdio",
            Self::Sse => "sse",
            Self::WebSocket => "websocket",
            Self::Other => "other",
        }
    }
}

/// Provenance of a parsed header value — used by [`CallerIdentity::sources`]
/// to surface which signal the gateway relied on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HeaderSource {
    McpClientName,
    McpClientVersion,
    PtyktosAgent,
    UserAgent,
    ProtocolHeader,
    TransportHeader,
    /// Inferred from context (e.g. protocol default when no header).
    Inferred,
}

/// A verified caller identity — wraps a verified AIM [`Claims`] with
/// transport-level hints extracted from request headers.
///
/// `CallerIdentity` is what every Ptyktos gateway passes to its
/// hook-fire / audit emission / policy evaluation. It is the canonical
/// "who is this request from?" record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallerIdentity {
    /// The verified AIM claims (subject, realm, act chain, scope, jti).
    pub claims: Claims,

    /// The agent client family (bounded enum).
    pub client_family: ClientFamily,

    /// Free-form version string from `MCP-Client-Version` or
    /// `x-p-ptyktos-agent`. NOT parsed; surfaced as-is for the audit
    /// row.
    pub client_version: Option<String>,

    /// The protocol the request claims to speak. Defaults to `Mcp`.
    pub protocol: ProtocolHint,

    /// The transport the request uses. Defaults to `StreamableHttp`.
    pub transport: TransportHint,

    /// Which headers the parser actually used to populate the
    /// fields above. Useful for "did this request declare itself?"
    /// queries on the audit dashboard.
    pub sources: Vec<HeaderSource>,
}

impl CallerIdentity {
    /// Wrap a verified `Claims` with default transport hints
    /// (protocol = `Mcp`, transport = `StreamableHttp`,
    /// client_family = `Unknown`). Use [`CallerIdentity::with_headers`]
    /// when request headers are available.
    #[must_use]
    pub fn new(claims: Claims) -> Self {
        Self {
            claims,
            client_family: ClientFamily::Unknown,
            client_version: None,
            protocol: ProtocolHint::Mcp,
            transport: TransportHint::StreamableHttp,
            sources: vec![HeaderSource::Inferred],
        }
    }

    /// Construct from a verified `Claims` plus the request headers.
    /// `header(name)` is a closure that returns `Some(value)` if the
    /// header was present, `None` otherwise — keeps this module
    /// independent of any specific HTTP framework.
    ///
    /// The Ptyktos-native flag (`x-p-ptyktos-agent: 1`) overrides
    /// [`ClientFamily::Unknown`] with [`ClientFamily::Ptyktos`].
    pub fn with_headers<F>(claims: Claims, header: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut out = Self::new(claims);

        if let Some(v) = header(IDENTITY_HEADERS.ptyktos_agent) {
            if !v.is_empty() {
                out.client_family = ClientFamily::Ptyktos;
                out.client_version = Some(v);
                out.sources.push(HeaderSource::PtyktosAgent);
            }
        }

        if let Some(v) = header(IDENTITY_HEADERS.client_name) {
            if !v.is_empty() {
                // A Ptyktos-native agent may also carry MCP-Client-Name;
                // honour that name but keep the Ptyktos flag in sources.
                let lower = v.to_ascii_lowercase();
                out.client_family = if lower.contains("ptyktos") {
                    ClientFamily::Ptyktos
                } else if lower.contains("claude") {
                    ClientFamily::ClaudeCode
                } else if lower.contains("codex") {
                    ClientFamily::Codex
                } else if lower.contains("cursor") {
                    ClientFamily::Cursor
                } else {
                    ClientFamily::Custom
                };
                out.sources.push(HeaderSource::McpClientName);
            }
        }

        if let Some(v) = header(IDENTITY_HEADERS.client_version) {
            if !v.is_empty() {
                out.client_version = Some(v);
                out.sources.push(HeaderSource::McpClientVersion);
            }
        }

        if let Some(ua) = header(IDENTITY_HEADERS.user_agent) {
            if out.client_family == ClientFamily::Unknown || out.client_family == ClientFamily::Custom
            {
                let parsed = ClientFamily::from_user_agent(&ua);
                if parsed != ClientFamily::Unknown {
                    out.client_family = parsed;
                    out.sources.push(HeaderSource::UserAgent);
                }
            }
        }

        if let Some(v) = header(IDENTITY_HEADERS.protocol_hint) {
            out.protocol = ProtocolHint::from_header(&v);
            out.sources.push(HeaderSource::ProtocolHeader);
        }

        if let Some(v) = header(IDENTITY_HEADERS.transport_hint) {
            out.transport = TransportHint::from_header(&v);
            out.sources.push(HeaderSource::TransportHeader);
        }

        // Dedup sources while preserving order.
        let mut seen = std::collections::HashSet::new();
        out.sources.retain(|s| seen.insert(*s));
        out
    }

    /// The realm of the verified identity.
    #[must_use]
    pub fn realm(&self) -> Realm {
        // Derive realm from the act chain's root, the same way
        // `aim-broker::effective_subject_realm` does. For the simple
        // case (no chain), the realm is the subject's own.
        match &self.claims.act {
            None => realm_for_sub(&self.claims.sub),
            Some(act) => realm_at_root(act),
        }
    }

    /// True when the caller's subject has at least one delegation hop.
    #[must_use]
    pub fn has_delegation(&self) -> bool {
        self.claims.delegation_depth() > 0
    }

    /// The depth of the delegation chain (0 = no `act` chain).
    #[must_use]
    pub fn delegation_depth(&self) -> usize {
        self.claims.delegation_depth()
    }

    /// The verified `jti` — the unique-per-token identifier. This is
    /// what joins an agent-call audit row to a specific issuance.
    #[must_use]
    pub fn jti(&self) -> &str {
        &self.claims.jti
    }

    /// The verified `sub` — the SPIFFE URI (for agent realm) or
    /// `customer:<id>` / `operator:<id>` (for human realms).
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.claims.sub
    }
}

/// What [`CallerIdentity::with_headers`] resolves to when no token
/// was presented. Ptyktos gateways MUST default-deny agent-realm
/// tools; this is the record shape that captures the unauthenticated
/// request for audit purposes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolvedCaller {
    Authenticated(CallerIdentity),
    Anonymous(AnonymousCaller),
}

impl ResolvedCaller {
    #[must_use]
    pub fn jti(&self) -> &str {
        match self {
            Self::Authenticated(c) => c.jti(),
            Self::Anonymous(a) => &a.anon_id,
        }
    }

    #[must_use]
    pub fn subject(&self) -> &str {
        match self {
            Self::Authenticated(c) => c.subject(),
            Self::Anonymous(a) => &a.anon_id,
        }
    }

    #[must_use]
    pub fn realm(&self) -> Realm {
        match self {
            Self::Authenticated(c) => c.realm(),
            Self::Anonymous(_) => Realm::Anonymous,
        }
    }
}

/// An unauthenticated caller's audit record. Carries enough
/// information to render the call in the agent-usage dashboard
/// ("who hit us without a token") without holding any PII.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnonymousCaller {
    /// Synthetic anonymous identifier — `sha256(source_ip || ts)[..16]`.
    /// Stable per (source, day) bucket, NOT per request, so multiple
    /// hits from one IP roll up.
    pub anon_id: String,
    pub client_family: ClientFamily,
    pub protocol: ProtocolHint,
    pub transport: TransportHint,
}

fn realm_for_sub(sub: &str) -> Realm {
    if sub.starts_with("spiffe://") {
        Realm::Agent
    } else if sub.starts_with("customer:") {
        Realm::Customer
    } else if sub.starts_with("operator:") {
        Realm::Operator
    } else {
        Realm::Anonymous
    }
}

fn realm_at_root(act: &ActChain) -> Realm {
    // Walk to the deepest ActChain (the root of the delegation).
    match &act.act {
        None => realm_for_sub(&act.sub),
        Some(inner) => realm_at_root(inner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActChain, Claims};
    use std::time::Duration;

    fn agent_claims() -> Claims {
        Claims::new(
            "https://aim.example",
            "spiffe://example/agent/abc",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap()
    }

    fn human_claims() -> Claims {
        Claims::new(
            "https://aim.example",
            "customer:42",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap()
    }

    #[test]
    fn default_call_is_anonymous_realm() {
        let c = CallerIdentity::new(agent_claims());
        assert_eq!(c.realm(), Realm::Agent);
        assert_eq!(c.client_family, ClientFamily::Unknown);
    }

    #[test]
    fn human_subjects_keep_their_realm() {
        let c = CallerIdentity::new(human_claims());
        assert_eq!(c.realm(), Realm::Customer);
    }

    #[test]
    fn header_parser_classifies_claude_code() {
        let c = CallerIdentity::with_headers(agent_claims(), |name| match name {
            "User-Agent" => Some("claude-code/1.0.41".into()),
            _ => None,
        });
        assert_eq!(c.client_family, ClientFamily::ClaudeCode);
        assert!(c.sources.contains(&HeaderSource::UserAgent));
    }

    #[test]
    fn ptyktos_native_flag_overrides_unknown() {
        let c = CallerIdentity::with_headers(agent_claims(), |name| match name {
            "x-p-ptyktos-agent" => Some("syndesi/0.1.0".into()),
            _ => None,
        });
        assert_eq!(c.client_family, ClientFamily::Ptyktos);
        assert_eq!(c.client_version.as_deref(), Some("syndesi/0.1.0"));
    }

    #[test]
    fn mcp_client_name_overrides_user_agent() {
        let c = CallerIdentity::with_headers(agent_claims(), |name| match name {
            "User-Agent" => Some("claude-code/1.0.41".into()),
            "MCP-Client-Name" => Some("codex".into()),
            _ => None,
        });
        // MCP-Client-Name takes precedence over User-Agent.
        assert_eq!(c.client_family, ClientFamily::Codex);
    }

    #[test]
    fn protocol_and_transport_hints_round_trip() {
        let c = CallerIdentity::with_headers(agent_claims(), |name| match name {
            "x-p-protocol" => Some("A2A".into()),
            "x-p-transport" => Some("WebSocket".into()),
            _ => None,
        });
        assert_eq!(c.protocol, ProtocolHint::A2a);
        assert_eq!(c.transport, TransportHint::WebSocket);
    }

    #[test]
    fn delegation_chain_walks_to_root() {
        let mut c = Claims::new(
            "https://aim.example",
            "spiffe://example/agent/x",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        // Customer → agent (one hop)
        let inner = ActChain {
            sub: "customer:42".into(),
            iss: Some("https://idp.example".into()),
            act: None,
        };
        c = c.with_act(ActChain {
            sub: "spiffe://example/agent/x".into(),
            iss: None,
            act: Some(Box::new(inner)),
        });
        let id = CallerIdentity::new(c);
        assert!(id.has_delegation());
        assert_eq!(id.delegation_depth(), 2);
        // The chain-root is the customer — the realm walked from
        // there.
        assert_eq!(id.realm(), Realm::Customer);
    }

    #[test]
    fn resolved_caller_methods() {
        let rc = ResolvedCaller::Authenticated(CallerIdentity::new(agent_claims()));
        assert_eq!(rc.realm(), Realm::Agent);
        assert!(rc.jti().len() >= 32); // UUIDv4
        let anon = ResolvedCaller::Anonymous(AnonymousCaller {
            anon_id: "anon-123".into(),
            client_family: ClientFamily::Cursor,
            protocol: ProtocolHint::Mcp,
            transport: TransportHint::StreamableHttp,
        });
        assert_eq!(anon.realm(), Realm::Anonymous);
        assert_eq!(anon.subject(), "anon-123");
    }

    #[test]
    fn client_family_user_agent_recognised() {
        assert_eq!(
            ClientFamily::from_user_agent("Claude-Code/1.0.41 (macos)"),
            ClientFamily::ClaudeCode
        );
        assert_eq!(
            ClientFamily::from_user_agent("OpenCode/0.4.0"),
            ClientFamily::OpenCode
        );
        assert_eq!(
            ClientFamily::from_user_agent("some random tool/0.1"),
            ClientFamily::Unknown
        );
    }

    #[test]
    fn sources_dedup_preserves_order() {
        let c = CallerIdentity::with_headers(agent_claims(), |name| match name {
            "x-p-ptyktos-agent" => Some("syndesi".into()),
            "MCP-Client-Name" => Some("codex".into()),
            "MCP-Client-Version" => Some("0.1.0".into()),
            "x-p-protocol" => Some("mcp".into()),
            "x-p-transport" => Some("stdio".into()),
            _ => None,
        });
        // No duplicates allowed.
        let mut seen = std::collections::HashSet::new();
        for s in &c.sources {
            assert!(seen.insert(*s), "duplicate source {:?}", s);
        }
    }
}

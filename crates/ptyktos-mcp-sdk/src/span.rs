//! OTel span attribute constants + the `McpSpanContext` value object.
//!
//! The canonical Ptyktos MCP span attribute set is enumerated here.
//! Closed enum (per the agent-observability plan, Section 3.7):
//! bounded cardinality on metrics, free on spans.
//!
//! ## Why a value object instead of an OTel trait
//!
//! The OTel feature is gated behind `ptyktos-mcp-sdk/otel`. The
//! `McpSpanContext` is the no-feature surface — it carries the data
//! that becomes an OTel span when the feature is on, and is a plain
//! data struct otherwise. Hosted MCP servers that don't enable OTel
//! still get audit-row emission (which is the binding contract);
//! OTel is for the dashboards.

use crate::VERSION;

/// The canonical Ptyktos MCP span attribute names. Closed set;
/// adding a new attribute is a wire-contract change (require
/// agent-observability-plan amendment).
pub struct SpanAttribute;

impl SpanAttribute {
    /// `ptyktos.mcp_server` — the server name (bounded cardinality).
    pub const MCP_SERVER: &'static str = "ptyktos.mcp_server";
    /// `ptyktos.tool_name` — the tool name (bounded by `tools/list`).
    pub const TOOL_NAME: &'static str = "ptyktos.tool_name";
    /// `ptyktos.request_shape_hash` — sha256 base64url of the args.
    pub const REQUEST_SHAPE_HASH: &'static str = "ptyktos.request_shape_hash";
    /// `ptyktos.status` — outcome (closed enum).
    pub const STATUS: &'static str = "ptyktos.status";
    /// `ptyktos.policy_decision` — closed enum.
    pub const POLICY_DECISION: &'static str = "ptyktos.policy_decision";
    /// `ptyktos.client_family` — closed enum.
    pub const CLIENT_FAMILY: &'static str = "ptyktos.client_family";
    /// `ptyktos.tenant_id` — operator-assigned, bounded by tenant count.
    pub const TENANT_ID: &'static str = "ptyktos.tenant_id";
    /// `ptyktos.downstream.kind` — `http`, `db.query`, `queue`,
    /// `connector.<name>`.
    pub const DOWNSTREAM_KIND: &'static str = "ptyktos.downstream.kind";
    /// `ptyktos.downstream.target` — destination URL / table / queue.
    pub const DOWNSTREAM_TARGET: &'static str = "ptyktos.downstream.target";
    /// `ptyktos.mcp_sdk_version` — the SDK version that emitted the
    /// span. Useful for surfacing stale-SDK deployments.
    pub const SDK_VERSION: &'static str = "ptyktos.mcp_sdk_version";
}

/// A span context the SDK carries through one `tools/call`. Built
/// by the SDK's `McpHandler::handle_call` from the request, then
/// populated as the handler progresses.
#[derive(Clone, Debug)]
pub struct McpSpanContext {
    /// 32-char lowercase hex W3C `traceparent` trace-id. Either
    /// extracted from the incoming `traceparent` header or
    /// generated.
    pub trace_id: String,
    /// 16-char lowercase hex W3C `traceparent` span-id.
    pub span_id: String,
    /// Optional parent span id (when the call is a child of a
    /// chat-completion span from `ai-gateway`).
    pub parent_span_id: Option<String>,
    /// The MCP server name (matches the `ptyktos.mcp_server`
    /// attribute).
    pub mcp_server: String,
    /// The tool name.
    pub tool_name: String,
}

impl McpSpanContext {
    /// Build a fresh context with a generated trace-id + span-id.
    /// Use when the request has no incoming `traceparent`.
    #[must_use]
    pub fn generate(mcp_server: impl Into<String>, tool_name: impl Into<String>) -> Self {
        use sha2::{Digest, Sha256};
        use uuid::Uuid;

        // A fresh trace_id per call when no upstream traceparent is
        // present. The SDK uses the SHA-256 of a UUIDv7 to satisfy
        // the 32-char lowercase hex invariant; the input is
        // server-local so collision is negligible.
        let mut h = Sha256::new();
        h.update(Uuid::new_v4().as_bytes());
        let digest = h.finalize();
        let trace_id = hex_lower(&digest[..16]);
        let span_id = hex_lower(&digest[16..24]);

        Self {
            trace_id,
            span_id,
            parent_span_id: None,
            mcp_server: mcp_server.into(),
            tool_name: tool_name.into(),
        }
    }

    /// Attach a parent span-id (the chat-completion span that
    /// initiated this MCP call).
    #[must_use]
    pub fn with_parent_span_id(mut self, parent: impl Into<String>) -> Self {
        self.parent_span_id = Some(parent.into());
        self
    }

    /// The SDK version. Surfaced as a span attribute + audit-row
    /// tag.
    #[must_use]
    pub const fn sdk_version() -> &'static str {
        VERSION
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_trace_id_is_32_lowercase_hex() {
        let ctx = McpSpanContext::generate("ptyktos-webfold", "create_incident");
        assert_eq!(ctx.trace_id.len(), 32);
        assert!(ctx
            .trace_id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(ctx.span_id.len(), 16);
        assert!(ctx
            .span_id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(ctx.mcp_server, "ptyktos-webfold");
        assert_eq!(ctx.tool_name, "create_incident");
        assert_eq!(ctx.parent_span_id, None);
    }

    #[test]
    fn parent_span_id_attaches() {
        let ctx = McpSpanContext::generate("ptyktos-webfold", "create_incident")
            .with_parent_span_id("aabbccddeeff0011");
        assert_eq!(ctx.parent_span_id.as_deref(), Some("aabbccddeeff0011"));
    }

    #[test]
    fn sdk_version_is_set() {
        let v = McpSpanContext::sdk_version();
        assert!(!v.is_empty());
    }

    #[test]
    fn attribute_constants_are_stable() {
        assert_eq!(SpanAttribute::MCP_SERVER, "ptyktos.mcp_server");
        assert_eq!(SpanAttribute::TOOL_NAME, "ptyktos.tool_name");
        assert_eq!(
            SpanAttribute::REQUEST_SHAPE_HASH,
            "ptyktos.request_shape_hash"
        );
        assert_eq!(SpanAttribute::SDK_VERSION, "ptyktos.mcp_sdk_version");
    }
}

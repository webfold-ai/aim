//! `ptyktos-mcp-sdk` — hosted-MCP server SDK.
//!
//! Per the Ptyktos agent-observability plan (Phase 7.1,
//! `~/projects/ptyktos/drafts/agent-observability-stack/README.md`),
//! every Ptyktos-hosted MCP server (`webfold`, `syndesi` server-side,
//! `pii-svc`) needs an SDK that wraps its tool handlers with the
//! canonical Ptyktos OTel span family — so the spans survive a
//! `conduit` outage and the agent-usage audit row is emitted from
//! the server side, not just the gateway.
//!
//! ## Span family
//!
//! The SDK emits one OTel span per `tools/call` invocation:
//!
//! - `ptyktos.mcp.initialize` — MCP session initialise
//! - `ptyktos.mcp.tools.list` — `tools/list` (catalog render)
//! - `ptyktos.mcp.tools.call` — top-level `tools/call`
//! - `ptyktos.mcp.tool.validate` — argument validation against schema
//! - `ptyktos.mcp.tool.authorize` — server-side authorisation check
//! - `ptyktos.mcp.tool.execute` — actual tool body
//! - `ptyktos.mcp.downstream.http` — outbound HTTP from the tool body
//! - `ptyktos.mcp.downstream.db` — outbound DB query
//! - `ptyktos.mcp.tool.response.serialize` — response shaping
//!
//! These match the canonical names in `docs/agent-observability.md` §
//! "Span family".
//!
//! ## Audit-row emission
//!
//! Every `tools/call` that reaches `tool.execute` produces one
//! `ptyktos.agent_usage.v1` row, regardless of whether `conduit` is
//! in the path. The SDK writes the row through a [`McpAuditSink`]
//! (in-memory test sink by default; pluggable). The same row joins
//! to the gateway-emitted row by `trace_id` + `tool_name` +
//! `request_shape_hash`.
//!
//! ## PII discipline
//!
//! The SDK captures argument keys (NEVER values) for the audit
//! row's `argument_keys`. The `request_shape_hash` is computed from
//! the canonical-JSON form of the arguments via
//! `aim_core::shape_hash_from_value`. The SDK does NOT capture the
//! raw argument values, full prompt, or response body — those are
//! the gateway's concern, with operator-configured redaction.
//!
//! ## Sibling but independent of `conduit`
//!
//! The SDK is a sibling to `conduit`, not a downstream consumer.
//! Hosted MCP servers can use the SDK without depending on the
//! federation/registry code in `conduit`. The shared wire contract
//! is `ptyktos.agent_usage.v1` (in `aim-core`).

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]

mod audit;
mod cache;
mod handler;
mod shape;
mod span;

pub use audit::{InMemoryAuditSink, JsonLinesAuditSink, McpAuditSink, NoopAuditSink};
pub use handler::{McpHandler, McpToolCall, McpToolResult, ToolError, ToolOutcome};
pub use shape::{argument_keys, canonical_bytes, shape_hash};
pub use span::{McpSpanContext, SpanAttribute};
pub use cache::{CacheContract, CacheHint};

// Re-export the wire contract types so SDK consumers don't need to
// pin `aim-core` separately.
pub use aim_core::{AgentUsageEvent, CallerIdentity, EventStatus, PolicyDecision};

/// SDK version, set by Cargo. Surfaced in audit-row `ptyktos.mcp_sdk_version`
/// attribute.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

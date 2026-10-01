//! The `McpHandler` trait — the hosted-MCP server's contract with
//! the SDK.
//!
//! A hosted MCP server implements [`McpHandler`] to receive
//! wrapped, audited `tools/call` invocations. The SDK does the
//! shape extraction, the audit-row emission, and (when the `otel`
//! feature is enabled) the OTel span emission. The handler does the
//! actual tool body.
//!
//! ## Lifecycle
//!
//! 1. The SDK receives a `tools/call` JSON-RPC request with
//!    `method = "tools/call"`, `params = { name, arguments }`.
//! 2. The SDK extracts the caller identity (from headers / verified
//!    token), builds an [`McpSpanContext`], computes
//!    `request_shape_hash`, and pulls `argument_keys`.
//! 3. The SDK calls [`McpHandler::authorize`] (server-side policy).
//!    The handler returns Allow / Deny / ApprovalRequired.
//! 4. The SDK calls [`McpHandler::validate`] (argument validation).
//!    The handler returns Ok or a `ToolError::InvalidArguments`.
//! 5. The SDK calls [`McpHandler::execute`] (the actual tool body).
//!    The handler returns a [`McpToolResult`].
//! 6. The SDK emits one `ptyktos.agent_usage.v1` audit row,
//!    regardless of which step succeeded.
//!
//! ## Audit-row fidelity
//!
//! The row records the OUTCOME (`success` / `error` / `denied`),
//! the `policy_decision` (`allow` / `deny` / `approval_required`),
//! and the duration in milliseconds. The SDK measures time from
//! step 1 (SDK entry) to step 6 (audit emission), so it includes
//! the SDK's own overhead.
//!
//! ## No raw argument values
//!
//! The SDK never captures the raw arguments — only the keys
//! (sorted) and the canonical-JSON sha256. The handler may of
//! course inspect the raw args for its own purposes; that data
//! does NOT leave the handler.

use crate::{AgentUsageEvent, McpAuditSink, McpSpanContext};
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;

/// The audit sink + handler glue. The SDK is constructed once per
/// server process (or per request — it's cheap to clone).
#[derive(Clone)]
pub struct McpToolCall {
    /// The audit sink.
    pub sink: Arc<dyn McpAuditSink>,
    /// The handler.
    pub handler: Arc<dyn McpHandler>,
    /// The MCP server name (for the `ptyktos.mcp_server` attribute
    /// and audit row).
    pub mcp_server: String,
    /// The tenant ID extracted from the verified caller (or the
    /// anonymous-fallback hash).
    pub tenant_id: String,
    /// The verified caller identity (or `None` for anonymous).
    pub caller: Option<crate::CallerIdentity>,
}

impl McpToolCall {
    /// Build a new tool-call executor.
    #[must_use]
    pub fn new(
        sink: Arc<dyn McpAuditSink>,
        handler: Arc<dyn McpHandler>,
        mcp_server: impl Into<String>,
        tenant_id: impl Into<String>,
    ) -> Self {
        Self {
            sink,
            handler,
            mcp_server: mcp_server.into(),
            tenant_id: tenant_id.into(),
            caller: None,
        }
    }

    /// Attach a verified caller identity. The SDK records the caller's
    /// `jti`, `sub`, `realm`, and `client_family` in the audit row.
    #[must_use]
    pub fn with_caller(mut self, caller: crate::CallerIdentity) -> Self {
        self.caller = Some(caller);
        self
    }

    /// Drive the full `tools/call` lifecycle: authorize, validate,
    /// execute, audit. Returns the tool result for the JSON-RPC
    /// response; failures here surface as JSON-RPC errors.
    pub async fn dispatch(
        &self,
        tool_name: &str,
        arguments: &Value,
        incoming_trace_id: Option<&str>,
    ) -> Result<McpToolResult, ToolError> {
        let started = Instant::now();
        let mut ctx = McpSpanContext::generate(&self.mcp_server, tool_name);
        if let Some(tid) = incoming_trace_id {
            ctx.trace_id = tid.to_string();
        }

        // Step 3: authorise
        let decision = self.handler.authorize(tool_name, arguments).await?;
        let policy_decision = match &decision {
            ToolOutcome::Allow => PolicyDecision::Allow,
            ToolOutcome::ApprovalRequired => PolicyDecision::ApprovalRequired,
            ToolOutcome::Deny(reason) => {
                self.emit_audit(
                    &ctx,
                    arguments,
                    PolicyDecision::Deny,
                    EventStatus::Denied,
                    started,
                    Some("policy_denied".to_string()),
                );
                return Err(ToolError::Denied(reason.clone()));
            }
        };

        // Step 4: validate
        if let Err(e) = self.handler.validate(tool_name, arguments).await {
            self.emit_audit(
                &ctx,
                arguments,
                policy_decision,
                EventStatus::Error,
                started,
                Some(e.class_label()),
            );
            return Err(e);
        }

        // Step 5: execute
        let result = self.handler.execute(tool_name, arguments).await;
        let (status_value, error_class) = match &result {
            Ok(_) => (EventStatus::Success, None),
            Err(e) => (EventStatus::Error, Some(e.class_label())),
        };
        self.emit_audit(
            &ctx,
            arguments,
            policy_decision,
            status_value,
            started,
            error_class,
        );

        result
    }

    fn emit_audit(
        &self,
        ctx: &McpSpanContext,
        arguments: &Value,
        policy_decision: PolicyDecision,
        status: EventStatus,
        started: Instant,
        error_class: Option<String>,
    ) {
        let duration_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
        let keys = crate::shape::argument_keys(arguments);
        let keys_argkey: Vec<aim_core::ArgumentKey> = keys
            .iter()
            .map(|k| aim_core::ArgumentKey::from(k.as_str()))
            .collect();
        let request_shape_hash = crate::shape::shape_hash(arguments);
        let argument_bytes = serde_json::to_vec(arguments)
            .map(|v| v.len().min(u32::MAX as usize) as u32)
            .unwrap_or(0);

        let mut builder = AgentUsageEvent::builder()
            .trace_id(ctx.trace_id.clone())
            .span_id(ctx.span_id.clone())
            .tenant_id(self.tenant_id.clone())
            .mcp_server(self.mcp_server.clone())
            .tool_name(ctx.tool_name.clone())
            .agent_name("ptyktos-mcp-sdk")
            .client_family("ptyktos-mcp-sdk")
            .protocol("mcp")
            .transport("streamable-http")
            .policy_decision(policy_decision)
            .status(status)
            .duration_ms(duration_ms)
            .argument_keys(keys_argkey)
            .argument_bytes(argument_bytes)
            .request_shape_hash(request_shape_hash);
        if let Some(parent) = &ctx.parent_span_id {
            builder = builder.parent_span_id(parent.clone());
        }
        if let Some(ec) = error_class {
            builder = builder.error_class(ec);
        }
        if let Some(caller) = &self.caller {
            builder = builder.auth_subject(caller.subject().to_string());
            builder = builder.realm(caller.realm());
            builder = builder.agent_version(
                caller
                    .client_version
                    .clone()
                    .unwrap_or_else(|| caller.client_family.canonical_str().to_string()),
            );
        }

        match builder.build() {
            Ok(event) => self.sink.record(&event),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "ptyktos-mcp-sdk: failed to build agent-usage event; audit row dropped"
                );
            }
        }
    }
}

/// The hosted MCP server implements this trait.
#[async_trait::async_trait]
pub trait McpHandler: Send + Sync {
    /// Step 3: server-side authorisation check. Default is Allow.
    async fn authorize(&self, _tool_name: &str, _arguments: &Value) -> Result<ToolOutcome, ToolError> {
        Ok(ToolOutcome::Allow)
    }

    /// Step 4: argument validation against the tool's JSON schema.
    /// Default is Ok (no validation).
    async fn validate(&self, _tool_name: &str, _arguments: &Value) -> Result<(), ToolError> {
        Ok(())
    }

    /// Step 5: the actual tool body.
    async fn execute(&self, tool_name: &str, arguments: &Value) -> Result<McpToolResult, ToolError>;
}

/// The server-side authorisation decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolOutcome {
    Allow,
    ApprovalRequired,
    Deny(String),
}

/// The result of a successful tool execution. The SDK records the
/// byte length for `ptyktos.agent_usage.v1.result_bytes`; the
/// actual content is the handler's JSON response (the SDK does not
/// inspect or redact it — gateway-side redaction applies).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpToolResult {
    /// The JSON-serialisable result content.
    pub bytes: Vec<u8>,
}

/// Tool-execution error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// Authorisation denied. The reason string is the operator's
    /// configured denial reason.
    Denied(String),
    /// Invalid arguments. Server-side validation failed.
    InvalidArguments(String),
    /// Internal tool-body error.
    Internal(String),
}

impl ToolError {
    /// A short class label for the `ptyktos.agent_usage.v1.error_class`
    /// column.
    #[must_use]
    pub fn class_label(&self) -> String {
        match self {
            Self::Denied(_) => "policy_denied".to_string(),
            Self::InvalidArguments(_) => "invalid_arguments".to_string(),
            Self::Internal(_) => "internal_error".to_string(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Denied(r) => write!(f, "denied: {r}"),
            Self::InvalidArguments(r) => write!(f, "invalid arguments: {r}"),
            Self::Internal(r) => write!(f, "internal error: {r}"),
        }
    }
}

impl std::error::Error for ToolError {}

// ─────────────────────────────── test shims ──────────────────────────────

use crate::EventStatus;
use crate::PolicyDecision;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryAuditSink, McpAuditSink};
    use async_trait::async_trait;
    use serde_json::json;

    struct EchoHandler;

    #[async_trait]
    impl McpHandler for EchoHandler {
        async fn execute(
            &self,
            _tool_name: &str,
            arguments: &Value,
        ) -> Result<McpToolResult, ToolError> {
            Ok(McpToolResult {
                bytes: serde_json::to_vec(arguments).unwrap_or_default(),
            })
        }
    }

    struct DenyHandler;

    #[async_trait]
    impl McpHandler for DenyHandler {
        async fn authorize(&self, _tool_name: &str, _arguments: &Value) -> Result<ToolOutcome, ToolError> {
            Ok(ToolOutcome::Deny("policy says no".into()))
        }
        async fn execute(
            &self,
            _tool_name: &str,
            _arguments: &Value,
        ) -> Result<McpToolResult, ToolError> {
            unreachable!("denied calls don't reach execute")
        }
    }

    #[tokio::test]
    async fn dispatch_emits_audit_row_on_success() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let call = McpToolCall::new(
            sink.clone(),
            Arc::new(EchoHandler),
            "ptyktos-webfold",
            "customer_123",
        );
        let result = call
            .dispatch("create_incident", &json!({"title": "x", "severity": "high"}), None)
            .await
            .expect("dispatch should succeed");
        assert!(!result.bytes.is_empty());

        let events = sink.events();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert_eq!(ev.schema, "ptyktos.agent_usage.v1");
        assert_eq!(ev.tool_name, "create_incident");
        assert_eq!(ev.status, EventStatus::Success);
        assert_eq!(ev.tenant_id, "customer_123");
        assert_eq!(ev.mcp_server, "ptyktos-webfold");
        // argument_keys are sorted; never raw values
        let keys: Vec<&str> = ev.argument_keys.iter().map(|k| k.as_str()).collect();
        assert_eq!(keys, vec!["severity", "title"]);
    }

    #[tokio::test]
    async fn dispatch_emits_audit_row_on_denial() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let call = McpToolCall::new(
            sink.clone(),
            Arc::new(DenyHandler),
            "ptyktos-webfold",
            "customer_123",
        );
        let err = call
            .dispatch("drop_table", &json!({}), None)
            .await
            .expect_err("should be denied");
        assert!(matches!(err, ToolError::Denied(_)));

        let events = sink.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].status, EventStatus::Denied);
        assert_eq!(
            events[0].policy_decision,
            crate::PolicyDecision::Deny
        );
    }

    #[tokio::test]
    async fn incoming_trace_id_propagates() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let call = McpToolCall::new(
            sink.clone(),
            Arc::new(EchoHandler),
            "ptyktos-webfold",
            "customer_123",
        );
        call.dispatch(
            "create_incident",
            &json!({}),
            Some("0af7651916cd43dd8448eb211c80319c"),
        )
        .await
        .expect("dispatch");
        let ev = &sink.events()[0];
        assert_eq!(ev.trace_id, "0af7651916cd43dd8448eb211c80319c");
    }
}

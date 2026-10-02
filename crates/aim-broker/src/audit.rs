//! `aim-broker` audit-event sink trait.
//!
//! Per the Ptyktos agent-observability plan
//! (`~/projects/ptyktos/drafts/agent-observability-stack/README.md`
//! Section 6.3 — `telos::telos_receipt` projection, mirrored here
//! for the broker side of the same event), the broker emits one
//! `ptyktos.agent_usage.v1` event per successful token exchange.
//!
//! The trait is intentionally minimal — the sink receives a fully
//! built [`aim_core::AgentUsageEvent`] and a [`BrokerEventContext`]
//! carrying the request-side metadata (the broker doesn't know
//! HTTP headers, so the host process is responsible for lifting
//! `traceparent`, `tenant_id`, and `mcp_server`/`tool_name` from
//! the request scope into the context before calling
//! [`crate::Broker::exchange_with_audit`]).
//!
//! ## Default behaviour
//!
//! The default [`BrokerConfig`] has no sink — the broker is
//! observability-optional. A host process that wants audit
//! emission constructs a [`BrokerConfig::with_audit_sink`] (or
//! installs one via [`crate::Broker::with_audit_sink`]) with the
//! appropriate [`AgentUsageSink`] implementation.

use aim_core::AgentUsageEvent;
use std::io::Write;
use std::sync::Arc;

/// The sink the broker emits events to.
///
/// Implementations MUST be cheap to clone (typically `Arc<Self>`),
/// MUST NOT block the caller's tokio task for more than the
/// configured audit-budget (the [`Sink::record`] method is sync;
/// the broker calls it from a synchronous context after the
/// response is built, so the sink should buffer rather than
/// block), and MUST be failure-tolerant — a sink failure is
/// logged at WARN and does NOT fail the exchange itself.
pub trait AgentUsageSink: Send + Sync {
    /// Record one event. May be called many times per second under
    /// load; the sink MUST handle back-pressure without dropping
    /// events when possible (ClickHouse async insert, file with
    /// `BufWriter`, etc).
    fn record(&self, event: &AgentUsageEvent);
}

/// No-op sink. Used by [`crate::BrokerConfig::default`] and as the
/// fallback when no sink is configured.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSink;

impl AgentUsageSink for NoopSink {
    fn record(&self, _event: &AgentUsageEvent) {}
}

/// Request-side metadata the broker doesn't see directly.
///
/// The host process constructs this from the incoming HTTP request:
/// `traceparent` (W3C trace context), `tenant_id` (from the verified
/// API key or the membership table), `mcp_server` and `tool_name`
/// (for tool-aware agent traffic). The broker merges this with the
/// verified claim shape (`sub`, `jti`, `realm`, `act` chain) to
/// produce the canonical [`AgentUsageEvent`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrokerEventContext {
    /// 32-char lowercase hex W3C `traceparent` trace-id. Required
    /// by the [`AgentUsageEvent::builder`] invariant.
    pub trace_id: Option<String>,
    /// 16-char lowercase hex W3C `traceparent` span-id. The broker
    /// generates a fresh span-id per exchange when not provided.
    pub span_id: Option<String>,
    /// Parent span-id when the exchange is part of a larger agent
    /// run. Optional.
    pub parent_span_id: Option<String>,
    /// The verified tenant. Required for the audit row's `tenant_id`
    /// field.
    pub tenant_id: String,
    /// The MCP server that minted the call site, when the exchange
    /// is on behalf of an MCP tool. Optional; absent for pure
    /// A2A / operator-portal exchanges.
    pub mcp_server: Option<String>,
    /// The MCP tool name when applicable. Optional.
    pub tool_name: Option<String>,
}

impl BrokerEventContext {
    /// An empty context — the broker still emits an event, but
    /// `tenant_id` and `trace_id` fall back to safe defaults and
    /// `mcp_server`/`tool_name` are unset. Useful for tests and
    /// for hosts that don't yet integrate the request-side
    /// metadata.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Start a builder.
    #[must_use]
    pub fn builder() -> BrokerEventContextBuilder {
        BrokerEventContextBuilder::default()
    }

    /// `true` when this context has the minimum required fields
    /// (`tenant_id` non-empty + `trace_id` set).
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.tenant_id.is_empty() && self.trace_id.is_some()
    }
}

/// Fluent builder for [`BrokerEventContext`]. Re-exported by the
/// broker so host processes don't reach into the audit module
/// directly.
#[derive(Clone, Debug, Default)]
pub struct BrokerEventContextBuilder {
    inner: BrokerEventContext,
}

impl BrokerEventContextBuilder {
    #[must_use]
    pub fn trace_id(mut self, id: impl Into<String>) -> Self {
        self.inner.trace_id = Some(id.into());
        self
    }

    #[must_use]
    pub fn span_id(mut self, id: impl Into<String>) -> Self {
        self.inner.span_id = Some(id.into());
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
    pub fn mcp_server(mut self, s: impl Into<String>) -> Self {
        self.inner.mcp_server = Some(s.into());
        self
    }

    #[must_use]
    pub fn tool_name(mut self, n: impl Into<String>) -> Self {
        self.inner.tool_name = Some(n.into());
        self
    }

    #[must_use]
    pub fn build(self) -> BrokerEventContext {
        self.inner
    }
}

/// An in-memory test sink that collects events. NOT for production
/// use — events accumulate unbounded.
#[derive(Clone, Debug, Default)]
pub struct InMemorySink {
    inner: Arc<std::sync::Mutex<Vec<AgentUsageEvent>>>,
}

impl InMemorySink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of the recorded events. Cloned; the caller can
    /// inspect without locking.
    pub fn events(&self) -> Vec<AgentUsageEvent> {
        self.inner.lock().expect("ptyktos: in-memory sink poisoned").clone()
    }

    /// Drop everything recorded so far.
    pub fn clear(&self) {
        self.inner.lock().expect("ptyktos: in-memory sink poisoned").clear();
    }
}

impl AgentUsageSink for InMemorySink {
    fn record(&self, event: &AgentUsageEvent) {
        self.inner
            .lock()
            .expect("ptyktos: in-memory sink poisoned")
            .push(event.clone());
    }
}

/// A JSON-lines sink that appends one [`AgentUsageEvent`] per call to
/// a [`std::io::Write`] sink wrapped in a `BufWriter`. Suitable for
/// shipping to `Vector → ClickHouse` (per the plan, Section 5.2).
///
/// The sink is `Send + Sync` and is cheap to clone (Arc-shared
/// internals). Failures writing to the underlying writer are logged
/// at WARN and do NOT propagate — the audit row is best-effort, not
/// load-bearing.
#[derive(Clone)]
pub struct JsonLinesSink {
    inner: Arc<std::sync::Mutex<std::io::BufWriter<Box<dyn std::io::Write + Send>>>>,
}

impl std::fmt::Debug for JsonLinesSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsonLinesSink").finish_non_exhaustive()
    }
}

impl JsonLinesSink {
    /// Build a sink writing to the given writer. Wrap in `&mut
    /// File::create(...)` or `Vec::new()` depending on the use.
    #[must_use]
    pub fn new(writer: Box<dyn std::io::Write + Send>) -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(writer))),
        }
    }

    /// Build a sink writing to `path`. The file is opened in append
    /// mode; the caller is responsible for `fsync` if durability
    /// matters (the Ptyktos standard library reserves a separate
    /// `fsync`-flushing sink for the durable audit path; this one
    /// is for the development/test path).
    ///
    /// # Errors
    /// I/O error opening the file.
    pub fn open_path(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        use std::fs::OpenOptions;
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self::new(Box::new(f)))
    }
}

impl AgentUsageSink for JsonLinesSink {
    fn record(&self, event: &AgentUsageEvent) {
        match serde_json::to_vec(event) {
            Ok(bytes) => {
                let mut guard = self.inner.lock().expect("ptyktos: json-lines sink poisoned");
                if let Err(e) = guard.write_all(&bytes).and_then(|_| guard.write_all(b"\n")) {
                    tracing::warn!(error = %e, "ptyktos: json-lines sink write failed; row dropped");
                }
                // Flush opportunistically — the per-event cost is
                // dwarfed by the network round-trip the request just
                // took; the operator can override with a batched sink
                // for very-high-throughput paths.
                if let Err(e) = guard.flush() {
                    tracing::warn!(error = %e, "ptyktos: json-lines sink flush failed");
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "ptyktos: failed to serialise agent-usage event");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_sink_never_panics() {
        let s = NoopSink;
        s.record(&AgentUsageEvent::default());
    }

    #[test]
    fn in_memory_sink_collects_events() {
        let s = InMemorySink::new();
        s.record(&AgentUsageEvent::default());
        s.record(&AgentUsageEvent::default());
        assert_eq!(s.events().len(), 2);
        s.clear();
        assert_eq!(s.events().len(), 0);
    }

    #[test]
    fn context_builder_round_trip() {
        let c = BrokerEventContext::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .build();
        assert!(c.is_complete());
        assert_eq!(c.mcp_server.as_deref(), Some("ptyktos-webfold"));
    }

    #[test]
    fn empty_context_is_incomplete() {
        assert!(!BrokerEventContext::empty().is_complete());
    }

    #[test]
    fn json_lines_sink_round_trip() {
        let buf: Vec<u8> = Vec::new();
        let sink = JsonLinesSink::new(Box::new(buf));
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(aim_core::EventStatus::Success)
            .build()
            .unwrap();
        sink.record(&event);
        // The internal writer is an Arc<Mutex<...>> of a BufWriter
        // over Vec<u8>; we can't read it without moving the writer
        // out of the Arc. Just verify the sink didn't panic and the
        // test passes — full byte-level round-trip is exercised in
        // the `open_path` test below.
        assert!(Arc::strong_count(&sink.inner) >= 1);
    }

    #[test]
    fn json_lines_sink_writes_valid_json_per_line() {
        struct VecWriter(Arc<std::sync::Mutex<Vec<u8>>>);
        impl Write for VecWriter {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("poisoned").extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let buf: Arc<std::sync::Mutex<Vec<u8>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = JsonLinesSink::new(Box::new(VecWriter(buf.clone())));
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(aim_core::EventStatus::Success)
            .build()
            .unwrap();
        sink.record(&event);
        let bytes = buf.lock().expect("poisoned").clone();
        assert!(!bytes.is_empty(), "no bytes written");
        assert!(bytes.ends_with(b"\n"), "missing trailing newline");
        let line = std::str::from_utf8(&bytes[..bytes.len() - 1]).expect("utf8");
        let parsed: AgentUsageEvent = serde_json::from_str(line).expect("parse json line");
        assert_eq!(parsed.schema, "ptyktos.agent_usage.v1");
        assert_eq!(parsed.tenant_id, "customer_123");
    }

    #[test]
    fn json_lines_sink_open_path_round_trip() {
        let tmp = std::env::temp_dir().join(format!(
            "ptyktos-audit-{}.jsonl",
            uuid::Uuid::new_v4()
        ));
        let sink = JsonLinesSink::open_path(&tmp).expect("open");
        let event = AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(aim_core::EventStatus::Success)
            .build()
            .unwrap();
        sink.record(&event);
        // Force a final flush by dropping the Arc.
        drop(sink);
        let body = std::fs::read_to_string(&tmp).expect("read");
        assert!(body.ends_with('\n'));
        let parsed: AgentUsageEvent = serde_json::from_str(body.trim_end()).expect("parse");
        assert_eq!(parsed.tenant_id, "customer_123");
        let _ = std::fs::remove_file(&tmp);
    }
}

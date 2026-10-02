//! Audit sink for hosted-MCP servers.
//!
//! The SDK writes one `ptyktos.agent_usage.v1` row per `tools/call`
//! invocation to a [`McpAuditSink`]. Three reference implementations:
//!
//! - [`NoopAuditSink`] — default, no emission (tests + dev).
//! - [`InMemoryAuditSink`] — collects rows in a `Vec` for tests.
//! - [`JsonLinesAuditSink`] — appends one JSON line per row to a
//!   file (or any `Write`); same wire format as
//!   `aim_broker::JsonLinesSink`, suitable for `Vector → ClickHouse`.

use crate::AgentUsageEvent;
use std::io::Write;
use std::sync::Arc;

/// The audit-row sink trait. Mirrors `aim_broker::AgentUsageSink`
/// but lives in the SDK so hosted MCP servers don't need to depend
/// on `aim-broker` directly (and so the SDK can grow SDK-specific
/// shapes without churning the broker).
pub trait McpAuditSink: Send + Sync {
    /// Record one event. MUST NOT fail the caller — the SDK logs
    /// and continues on error.
    fn record(&self, event: &AgentUsageEvent);
}

/// No-op sink. Used by default and as the fallback.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopAuditSink;

impl McpAuditSink for NoopAuditSink {
    fn record(&self, _event: &AgentUsageEvent) {}
}

/// In-memory test sink. Cloned; the inner Vec is `Arc`-shared.
#[derive(Clone, Debug, Default)]
pub struct InMemoryAuditSink {
    inner: Arc<std::sync::Mutex<Vec<AgentUsageEvent>>>,
}

impl InMemoryAuditSink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot the recorded events.
    pub fn events(&self) -> Vec<AgentUsageEvent> {
        self.inner
            .lock()
            .expect("ptyktos-mcp-sdk: in-memory sink poisoned")
            .clone()
    }

    pub fn clear(&self) {
        self.inner
            .lock()
            .expect("ptyktos-mcp-sdk: in-memory sink poisoned")
            .clear();
    }
}

impl McpAuditSink for InMemoryAuditSink {
    fn record(&self, event: &AgentUsageEvent) {
        self.inner
            .lock()
            .expect("ptyktos-mcp-sdk: in-memory sink poisoned")
            .push(event.clone());
    }
}

/// JSON-lines sink. Appends one `AgentUsageEvent` per call as a
/// newline-terminated JSON document. Suitable for `Vector → ClickHouse`.
///
/// The internal writer is `Box<dyn Write + Send>` and is wrapped in a
/// `BufWriter` for throughput. The sink is best-effort: write
/// failures are logged at WARN and the row is dropped (matches
/// `aim-broker::JsonLinesSink` semantics).
#[derive(Clone)]
pub struct JsonLinesAuditSink {
    inner: Arc<std::sync::Mutex<std::io::BufWriter<Box<dyn Write + Send>>>>,
}

impl std::fmt::Debug for JsonLinesAuditSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsonLinesAuditSink").finish_non_exhaustive()
    }
}

impl JsonLinesAuditSink {
    /// Build a sink writing to the given writer.
    #[must_use]
    pub fn new(writer: Box<dyn Write + Send>) -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(writer))),
        }
    }

    /// Build a sink writing to `path` (append mode).
    ///
    /// # Errors
    /// I/O error opening the file.
    pub fn open_path(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        use std::fs::OpenOptions;
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self::new(Box::new(f)))
    }
}

impl McpAuditSink for JsonLinesAuditSink {
    fn record(&self, event: &AgentUsageEvent) {
        match serde_json::to_vec(event) {
            Ok(bytes) => {
                let mut guard = self
                    .inner
                    .lock()
                    .expect("ptyktos-mcp-sdk: json-lines sink poisoned");
                if let Err(e) = guard.write_all(&bytes).and_then(|_| guard.write_all(b"\n")) {
                    tracing::warn!(
                        error = %e,
                        "ptyktos-mcp-sdk: json-lines sink write failed; row dropped"
                    );
                }
                if let Err(e) = guard.flush() {
                    tracing::warn!(error = %e, "ptyktos-mcp-sdk: json-lines sink flush failed");
                }
            }
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "ptyktos-mcp-sdk: failed to serialise agent-usage event"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EventStatus;

    #[test]
    fn noop_sink_never_panics() {
        let s = NoopAuditSink;
        s.record(&AgentUsageEvent::default());
    }

    #[test]
    fn in_memory_sink_collects_events() {
        let s = InMemoryAuditSink::new();
        s.record(&AgentUsageEvent::default());
        s.record(&AgentUsageEvent::default());
        assert_eq!(s.events().len(), 2);
        s.clear();
        assert_eq!(s.events().len(), 0);
    }

    #[test]
    fn json_lines_sink_writes_one_event() {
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
        let sink = JsonLinesAuditSink::new(Box::new(VecWriter(buf.clone())));
        let event = crate::AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(EventStatus::Success)
            .build()
            .unwrap();
        sink.record(&event);
        let bytes = buf.lock().expect("poisoned").clone();
        assert!(bytes.ends_with(b"\n"));
        let line = std::str::from_utf8(&bytes[..bytes.len() - 1]).expect("utf8");
        let parsed: crate::AgentUsageEvent = serde_json::from_str(line).expect("parse json line");
        assert_eq!(parsed.schema, "ptyktos.agent_usage.v1");
        assert_eq!(parsed.tenant_id, "customer_123");
    }

    #[test]
    fn json_lines_sink_open_path_round_trip() {
        let tmp = std::env::temp_dir().join(format!(
            "ptyktos-mcp-sdk-{}.jsonl",
            uuid::Uuid::new_v4()
        ));
        let sink = JsonLinesAuditSink::open_path(&tmp).expect("open");
        let event = crate::AgentUsageEvent::builder()
            .trace_id("0af7651916cd43dd8448eb211c80319c")
            .span_id("b7ad6b7169203331")
            .tenant_id("customer_123")
            .mcp_server("ptyktos-webfold")
            .tool_name("create_incident")
            .agent_name("claude-code")
            .protocol("mcp")
            .transport("streamable-http")
            .status(EventStatus::Success)
            .build()
            .unwrap();
        sink.record(&event);
        drop(sink);
        let body = std::fs::read_to_string(&tmp).expect("read");
        assert!(body.ends_with('\n'));
        let parsed: crate::AgentUsageEvent = serde_json::from_str(body.trim_end()).expect("parse");
        assert_eq!(parsed.tenant_id, "customer_123");
        let _ = std::fs::remove_file(&tmp);
    }
}

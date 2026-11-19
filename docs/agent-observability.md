# Agent observability — Ptyktos/aim substrate

**Status:** Phase 5–6 of the Ptyktos agent-observability stack
(`~/projects/ptyktos/drafts/agent-observability-stack/README.md`).
Implements:

- **`aim-core::CallerIdentity`** — typed caller identity, header-aware
- **`aim-core::AgentUsageEvent`** — `ptyktos.agent_usage.v1` audit row
- **`aim-core::shape_hash_from_value`** — canonical `request_shape_hash`
  for the audit row (sha256, base64url)
- **`aim-broker::AgentUsageSink`** — audit-emission trait
  (`NoopSink`, `InMemorySink`, `JsonLinesSink`)
- **`aim-broker::Broker::exchange_with_audit`** — emits one audit row
  per successful exchange; idempotency-key cache hits do NOT
  re-emit
- **`ptyktos-redact`** — shared redaction crate for `secret:*`,
  PII (AU identifiers), and credentials; fail-closed for seeds

## Surface

### Caller identity (`aim-core::identity`)

```rust
use aim_core::{CallerIdentity, ClientFamily, ProtocolHint, TransportHint, IDENTITY_HEADERS};

let claims: Claims = /* verified AIM claims */;
let identity = CallerIdentity::with_headers(claims, |name| {
    request.headers().get(name).and_then(|v| v.to_str().ok().map(String::from))
});
assert_eq!(identity.client_family, ClientFamily::ClaudeCode);
assert_eq!(identity.protocol, ProtocolHint::Mcp);
```

### Audit event (`aim-core::schema`)

```rust
use aim_core::{AgentUsageEvent, EventStatus, PolicyDecision};

let event = AgentUsageEvent::builder()
    .trace_id("0af7651916cd43dd8448eb211c80319c")
    .span_id("b7ad6b7169203331")
    .tenant_id("customer_123")
    .mcp_server("ptyktos-webfold")
    .tool_name("create_incident")
    .agent_name("claude-code")
    .protocol("mcp")
    .transport("streamable-http")
    .status(EventStatus::Success)
    .duration_ms(284)
    .build()?;
```

The struct serialises as `ptyktos.agent_usage.v1`. Sinks (memoryfold,
caretakerd, ClickHouse) route on the `schema` field.

### Broker audit emission

```rust
use aim_broker::{Broker, BrokerEventContext, InMemorySink, /* ... */};
use std::sync::Arc;

let sink: Arc<dyn AgentUsageSink> = Arc::new(InMemorySink::new());
let broker = Broker::new(/* ... */).with_audit_sink(sink.clone());

let ctx = BrokerEventContext::builder()
    .trace_id(/* from W3C traceparent */)
    .span_id(/* this span */)
    .tenant_id(/* from verified API key */)
    .mcp_server("ptyktos-webfold")
    .tool_name("create_incident")
    .build();

broker.exchange_with_audit(&req, Some("op-42"), &ctx).await?;
// sink.events() now contains one row.
```

### Redaction (`ptyktos-redact`)

```rust
use ptyktos_redact::{DefaultClassifier, Redactor};

// Seedless: fails closed for secret kinds.
let r = Redactor::with_default_classifier();
let redacted = r.redact(b"contact alice@example.com")?;
// redacted: vec![Redacted { kind: Email, shape: ..., shape_hash: ..., ... }]

// Seeded: redacts secrets deterministically.
let r = Redactor::with_seed([0xAB; 32]);
let redacted = r.redact(b"Bearer AKIAIOSFODNN7EXAMPLE...")?;
// Each redaction carries a deterministic `redaction_id`
// (sha256(seed || kind || shape)), so the audit row joins.
```

## Wire contract

The audit-row shape is identical for every emitter:

| Field | Type | Cardinality rule |
|---|---|---|
| `schema` | string | always `"ptyktos.agent_usage.v1"` |
| `tenant_id` | string | operator-assigned, bounded by tenant count |
| `tool_name` | string | bounded by `tools/list` cardinality |
| `mcp_server` | string | bounded by federation size |
| `status` | enum | `success`, `error`, `denied`, `approval_required`, `approval_rejected`, `abandoned`, `pending` |
| `policy_decision` | enum | `allow`, `deny`, `unspecified`, `approval_required`, `approval_rejected` |
| `client_family` | string | bounded enum: `claude-code`, `codex`, `cursor`, `opencode`, `cline`, `windsurf`, `continue`, `aider`, `ptyktos`, `custom`, `unknown` |
| `request_shape_hash` | string | sha256 base64url — never raw args |
| `argument_keys` | array | keys only, never values |

Anything not in this set is a span attribute (high-cardinality OK
on spans, not on metrics). Bounded-cardinality discipline per the
Ptyktos standard-library control.

## Tests

- `aim-core`: 66 tests (includes 8 identity tests + 12 schema tests)
- `aim-broker`: 39 unit tests + 4 integration tests (audit_integration.rs)
- `ptyktos-redact`: 25 tests (classifier, shape, redactor)

Total: **134 tests passing**.

## Out of scope for Ptyktos/aim (separate Ptyktos repos)

The agent-observability plan also includes work that lives in other
Ptyktos repos (per the standard-library directive):

- **`conduit`** — `conduit::identity` consumer, `conduit::telos_gate`
  on `tools/call`, `conduit::otel` feature flag (Phase 5.4)
- **`memoryfold`** — `memoryfold::audit` Postgres/Iotadb sink,
  `memoryfold::audit_ch` ClickHouse feature flag (Phase 6.1)
- **`syndesi`** — TUI panel for the agent-usage view (Phase 6.3)
- **`caretakerd`** — HMAC-sealed `ptyktos.agent_usage.v1` index
  (Meta 6.6)
- **`margin`** — per-tool spend rule (Meta 6.7)

Each of those repos consumes `aim-core` types and `ptyktos-redact`
directly (no shared crate dependencies beyond `aim-core` for the
identity / schema types).

## `ptyktos-mcp-sdk` — hosted-MCP server SDK

**Phase 7.1 landed in Ptyktos/aim** (the only Phase 7 slice that
makes sense in this monorepo; the SDK is a sibling to `conduit`,
not a downstream consumer).

```rust
use ptyktos_mcp_sdk::{
    InMemoryAuditSink, McpAuditSink, McpHandler, McpToolCall, McpToolResult,
    ToolError, ToolOutcome,
};
use std::sync::Arc;

struct EchoHandler;
#[async_trait::async_trait]
impl McpHandler for EchoHandler {
    async fn execute(&self, _name: &str, args: &serde_json::Value)
        -> Result<McpToolResult, ToolError>
    {
        Ok(McpToolResult { bytes: serde_json::to_vec(args).unwrap_or_default() })
    }
}

let sink: Arc<dyn McpAuditSink> = Arc::new(InMemoryAuditSink::new());
let call = McpToolCall::new(sink, Arc::new(EchoHandler), "ptyktos-webfold", "customer_123");
call.dispatch("create_incident", &serde_json::json!({"title": "x"}), None).await?;
```

The SDK is sibling to `conduit`, not a downstream consumer. The
shared wire contract is `ptyktos.agent_usage.v1` (in `aim-core`).

Tests: 16 passing (sink round-trip, dispatch success/denial,
incoming trace-id propagation).

## License

- `aim-core`, `aim-broker`, `ptyktos-redact` — Apache-2.0
  (per `aim-workspace` `workspace.package.license`).
- The audit-row schema id `ptyktos.agent_usage.v1` is a Ptyktos
  standard-library name; the row format itself is unencumbered.

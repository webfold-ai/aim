//! Integration test: `Broker::exchange_with_audit` emits one
//! `ptyktos.agent_usage.v1` event per successful token exchange.
//!
//! This is the canonical wire-up the Ptyktos agent-observability
//! plan specifies in Section 5.2 + 6.3: a real broker, a real
//! signer, a real verifier, an in-memory may-act checker, an
//! in-memory idempotency store, and an [`InMemorySink`] that
//! collects what the broker emits.

use std::sync::Arc;
use std::time::Duration;

use aim_broker::{
    AllowAllMayActChecker, Broker, BrokerConfig, BrokerEventContext, InMemorySink,
    InMemoryVerifier, IssuerConfig,
};
use aim_core::{
    Claims, EventStatus, FileKeyStore, InMemoryIdempotency, JwtSigner, PolicyDecision, Realm,
};
use p256::elliptic_curve::rand_core::OsRng;
use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use p256::SecretKey;

fn rig() -> (
    Arc<JwtSigner>,
    InMemoryVerifier,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let sk = SecretKey::random(&mut OsRng);
    let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
    let pub_pem = sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
    std::fs::write(dir.path().join("k.active.pem"), priv_pem).unwrap();
    let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
    let signer = Arc::new(JwtSigner::new(store));
    let cfg = IssuerConfig::from_ec_pem("https://aim.example", Realm::Customer, pub_pem.as_bytes())
        .unwrap();
    let verifier = InMemoryVerifier::new(vec![cfg]);
    (signer, verifier, dir)
}

#[tokio::test]
async fn exchange_with_audit_emits_one_event_with_full_identity() {
    let (signer, verifier, _d) = rig();

    // Subject token: a customer in the Customer realm, audience
    // generic (no realm mapping), so no actor_token required.
    let subject_claims = Claims::new(
        "https://aim.example",
        "customer:42",
        vec!["https://gateway.example".into()],
        Duration::from_secs(60),
    )
    .unwrap();
    let subject_jwt = signer.sign(&subject_claims).await.unwrap();

    let sink = Arc::new(InMemorySink::new());
    let broker = Broker::new(
        signer,
        Arc::new(verifier),
        Arc::new(InMemoryIdempotency::default()),
        Arc::new(AllowAllMayActChecker),
        BrokerConfig::new("https://aim.example"),
    )
    .with_audit_sink(sink.clone());

    let req = aim_broker::ExchangeRequest {
        grant_type: aim_broker::TOKEN_EXCHANGE_GRANT.to_string(),
        subject_token: subject_jwt,
        subject_token_type: aim_broker::JWT_TOKEN_TYPE.to_string(),
        actor_token: None,
        actor_token_type: None,
        audience: vec!["https://gateway.example".into()],
        resource: None,
        scope: Some("hosting.read".into()),
        requested_token_type: None,
    };

    let ctx = BrokerEventContext::builder()
        .trace_id("0af7651916cd43dd8448eb211c80319c")
        .span_id("b7ad6b7169203331")
        .parent_span_id("aabbccddeeff0011")
        .tenant_id("customer_123")
        .mcp_server("ptyktos-webfold")
        .tool_name("create_incident")
        .build();

    let resp = broker
        .exchange_with_audit(&req, Some("op-42"), &ctx)
        .await
        .expect("exchange should succeed");

    assert_eq!(resp.token_type, "Bearer");
    assert_eq!(resp.expires_in, aim_broker::COMPOSITE_TTL.as_secs());
    // Scope attenuation: requested "hosting.read" but the subject
    // had no scope claim → attenuation returns None (cannot grant
    // scope the subject did not have).
    assert_eq!(resp.scope, None);

    // ── sink verification ───────────────────────────────
    let events = sink.events();
    assert_eq!(events.len(), 1, "expected one event per exchange");
    let ev = &events[0];

    // Schema id is the canonical Ptyktos agent-usage row.
    assert_eq!(ev.schema, "ptyktos.agent_usage.v1");
    // The host-supplied context carries through.
    assert_eq!(ev.tenant_id, "customer_123");
    assert_eq!(ev.trace_id, "0af7651916cd43dd8448eb211c80319c");
    assert_eq!(ev.span_id, "b7ad6b7169203331");
    assert_eq!(ev.parent_span_id.as_deref(), Some("aabbccddeeff0011"));
    assert_eq!(ev.mcp_server, "ptyktos-webfold");
    assert_eq!(ev.tool_name, "create_incident");
    // Broker fills in the success policy + status.
    assert_eq!(ev.policy_decision, PolicyDecision::Allow);
    assert_eq!(ev.status, EventStatus::Success);
    // Realm: the audience is generic (no realm mapping), so the
    // cross-realm gate passes without further constraints. The
    // subject's realm is Customer; the audit row records it.
    assert_eq!(ev.realm, Realm::Customer);
    // Auth subject carries the audience for joinability.
    assert!(
        ev.auth_subject.contains("aud=https://gateway.example"),
        "expected audience in auth_subject, got {:?}",
        ev.auth_subject
    );
}

#[tokio::test]
async fn exchange_with_audit_does_not_emit_on_denied_exchange() {
    let (signer, verifier, _d) = rig();

    // Customer subject + agent-realm audience — denied by
    // default-deny cross-realm without an actor_token.
    let subject_claims = Claims::new(
        "https://aim.example",
        "customer:42",
        vec!["https://aim-gateway-agent.example".into()],
        Duration::from_secs(60),
    )
    .unwrap();
    let subject_jwt = signer.sign(&subject_claims).await.unwrap();

    let sink = Arc::new(InMemorySink::new());
    let broker = Broker::new(
        signer,
        Arc::new(verifier),
        Arc::new(InMemoryIdempotency::default()),
        Arc::new(AllowAllMayActChecker),
        BrokerConfig::new("https://aim.example")
            .with_audience_realm("https://aim-gateway-agent.example", Realm::Agent),
    )
    .with_audit_sink(sink.clone());

    let req = aim_broker::ExchangeRequest {
        grant_type: aim_broker::TOKEN_EXCHANGE_GRANT.to_string(),
        subject_token: subject_jwt,
        subject_token_type: aim_broker::JWT_TOKEN_TYPE.to_string(),
        actor_token: None,
        actor_token_type: None,
        audience: vec!["https://aim-gateway-agent.example".into()],
        resource: None,
        scope: None,
        requested_token_type: None,
    };

    let ctx = BrokerEventContext::builder()
        .trace_id("0af7651916cd43dd8448eb211c80319c")
        .span_id("b7ad6b7169203331")
        .tenant_id("customer_123")
        .build();

    let result = broker
        .exchange_with_audit(&req, Some("op-43"), &ctx)
        .await;
    assert!(result.is_err(), "expected cross-realm denial");

    // No audit row emitted for denied exchanges — the audit row is
    // post-success only (per the plan: success → audit; denial →
    // separate Telos decision-receipt row, not this one).
    assert_eq!(sink.events().len(), 0);
}

#[tokio::test]
async fn exchange_idempotency_key_collapses_to_one_event() {
    let (signer, verifier, _d) = rig();

    let subject_claims = Claims::new(
        "https://aim.example",
        "customer:42",
        vec!["https://gateway.example".into()],
        Duration::from_secs(60),
    )
    .unwrap();
    let subject_jwt = signer.sign(&subject_claims).await.unwrap();

    let sink = Arc::new(InMemorySink::new());
    let broker = Broker::new(
        signer,
        Arc::new(verifier),
        Arc::new(InMemoryIdempotency::default()),
        Arc::new(AllowAllMayActChecker),
        BrokerConfig::new("https://aim.example"),
    )
    .with_audit_sink(sink.clone());

    let req = aim_broker::ExchangeRequest {
        grant_type: aim_broker::TOKEN_EXCHANGE_GRANT.to_string(),
        subject_token: subject_jwt,
        subject_token_type: aim_broker::JWT_TOKEN_TYPE.to_string(),
        actor_token: None,
        actor_token_type: None,
        audience: vec!["https://gateway.example".into()],
        resource: None,
        scope: None,
        requested_token_type: None,
    };

    let ctx = BrokerEventContext::builder()
        .trace_id("0af7651916cd43dd8448eb211c80319c")
        .span_id("b7ad6b7169203331")
        .tenant_id("customer_123")
        .build();

    // First call: cache miss → audit emitted.
    broker
        .exchange_with_audit(&req, Some("op-44"), &ctx)
        .await
        .expect("first call succeeds");
    assert_eq!(sink.events().len(), 1);

    // Second call with same idempotency key: cache hit → still one event.
    broker
        .exchange_with_audit(&req, Some("op-44"), &ctx)
        .await
        .expect("second call succeeds (cache hit)");
    assert_eq!(
        sink.events().len(),
        1,
        "cached exchange MUST NOT emit a duplicate audit row"
    );
}

#[test]
fn event_schema_round_trips_through_serde_json() {
    // The Ptyktos agent-usage row shape must serialise identically
    // through serde_json (the wire format memoryfold and the
    // JSON-Lines sink both consume).
    let ev = aim_core::AgentUsageEvent::builder()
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
        .result_bytes(1832)
        .retry_count(0)
        .build()
        .unwrap();
    let json = serde_json::to_string(&ev).unwrap();
    let parsed: aim_core::AgentUsageEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(ev, parsed);
    // Schema id is the first field so log-grep tools can route by it.
    assert!(json.starts_with(r#"{"schema":"ptyktos.agent_usage.v1""#));
}

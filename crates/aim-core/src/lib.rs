//! `aim-core` — types + traits + iter-16b's standalone implementations.
//!
//! Implements the `aim-core` portion of
//! [iter-16b](https://github.com/sanguinehost/ferrousgate/blob/release/v0.1/docs/specs/iter-16b-extract-aim.md)
//! — the standalone extraction from ferrousgate's iter-16
//! `twn-aim-core`. Three concrete implementations ship:
//!
//! - [`StubIssuer`] — always returns
//!   [`AimError::NotImplemented`] pointing at the iter-17 spec; iter-17
//!   replaces this with `RfcExchangeIssuer` (lives at
//!   `crates/aim-broker/`).
//! - [`StubVerifier`] — deterministic in-process verifier suitable for
//!   tests + the `aim-server` binary's no-real-IdP fallback. iter-16c
//!   re-implements the three concrete resolvers (Zeroid / Logto /
//!   Kanidm) inside AIM.
//! - [`MemoryStore`] — in-process [`TokenStore`] for the iter-16b
//!   binary. Persistent backends are deferred to iter-22.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod principal;
pub use principal::{DelegationStep, Principal, Realm};

mod error;
pub use error::AimError;

mod types;
pub use types::{IssueRequest, IssueResponse, VerifyRequest, VerifyResponse};

mod issuer;
pub use issuer::{StubIssuer, TokenIssuer};

mod verifier;
pub use verifier::{StubVerifier, TokenVerifier};

mod store;
pub use store::{MemoryStore, TokenStore};

/// Crate version (from `Cargo.toml`).
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    // ----- StubIssuer -----

    #[tokio::test]
    async fn stub_issuer_returns_not_implemented_pointing_at_iter17() {
        let issuer = StubIssuer::new();
        let req = IssueRequest {
            subject_token: "anything".into(),
            subject_token_type: "urn:ietf:params:oauth:token-type:jwt".into(),
            actor_token: None,
            actor_token_type: None,
            audience: vec![],
            resource: vec![],
            scope: None,
            requested_token_type: None,
        };
        let err = issuer.issue(&req).await.unwrap_err();
        match err {
            AimError::NotImplemented { spec } => {
                assert_eq!(spec, "docs/specs/iter-17-twn-aim-token-exchange.md");
            }
            other => panic!("expected NotImplemented, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn stub_issuer_name_is_stub() {
        assert_eq!(StubIssuer::new().name(), "stub");
    }

    #[test]
    fn not_implemented_display_references_iter17_spec_path() {
        let err = AimError::NotImplemented {
            spec: "docs/specs/iter-17-twn-aim-token-exchange.md",
        };
        let rendered = format!("{err}");
        assert!(
            rendered.contains("docs/specs/iter-17-twn-aim-token-exchange.md"),
            "Display did not include the spec path: {rendered}"
        );
    }

    // ----- StubVerifier -----

    fn alice() -> Principal {
        Principal {
            id: "customer:alice".into(),
            roles: vec!["engineer".into()],
            realm: Realm::Customer,
            delegation_chain: vec![],
        }
    }

    #[tokio::test]
    async fn stub_verifier_allow_returns_configured_principal() {
        let principal = alice();
        let verifier = StubVerifier::allowing(principal.clone());
        let resp = verifier
            .verify(&VerifyRequest {
                token: "ignored".into(),
            })
            .await
            .unwrap();
        assert_eq!(resp.principal, principal);
    }

    #[tokio::test]
    async fn stub_verifier_deny_returns_verify_error_with_reason() {
        let verifier = StubVerifier::denying("nope");
        let err = verifier
            .verify(&VerifyRequest {
                token: "ignored".into(),
            })
            .await
            .unwrap_err();
        match err {
            AimError::Verify(reason) => assert_eq!(reason, "nope"),
            other => panic!("expected Verify, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn stub_verifier_name_is_stub() {
        let verifier = StubVerifier::allowing(Principal::anonymous());
        assert_eq!(verifier.name(), "stub");
    }

    // ----- MemoryStore -----

    fn sample_issue_request() -> IssueRequest {
        IssueRequest {
            subject_token: "subj".into(),
            subject_token_type: "urn:ietf:params:oauth:token-type:jwt".into(),
            actor_token: Some("act".into()),
            actor_token_type: Some("urn:ietf:params:oauth:token-type:jwt".into()),
            audience: vec!["https://api.example".into()],
            resource: vec!["https://api.example/orders".into()],
            scope: Some("read:orders".into()),
            requested_token_type: Some("urn:ietf:params:oauth:token-type:access_token".into()),
        }
    }

    #[test]
    fn memory_store_record_and_lookup_round_trip() {
        let store = MemoryStore::new();
        let req = sample_issue_request();
        store.record_issuance("jti-1", &req).unwrap();
        let got = store.lookup("jti-1").unwrap();
        assert_eq!(got, Some(req));
    }

    #[test]
    fn memory_store_revoke_flips_bit_but_keeps_record() {
        let store = MemoryStore::new();
        let req = sample_issue_request();
        store.record_issuance("jti-1", &req).unwrap();
        assert!(!store.is_revoked("jti-1").unwrap());
        store.revoke("jti-1").unwrap();
        assert!(store.is_revoked("jti-1").unwrap());
        assert_eq!(store.lookup("jti-1").unwrap(), Some(req));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn memory_store_is_send_sync_across_tasks() {
        let store: Arc<dyn TokenStore> = Arc::new(MemoryStore::new());
        let s = Arc::clone(&store);
        let handle = tokio::spawn(async move {
            s.record_issuance("jti-tokio", &sample_issue_request())
                .unwrap();
        });
        handle.await.unwrap();
        assert!(store.lookup("jti-tokio").unwrap().is_some());
    }

    // ----- IssueRequest / IssueResponse serde shape -----

    #[test]
    fn issue_request_round_trips_with_all_optional_absent() {
        let req = IssueRequest {
            subject_token: "subj".into(),
            subject_token_type: "urn:ietf:params:oauth:token-type:jwt".into(),
            actor_token: None,
            actor_token_type: None,
            audience: vec![],
            resource: vec![],
            scope: None,
            requested_token_type: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains("actor_token"));
        assert!(!json.contains("audience"));
        assert!(!json.contains("scope"));
        let back: IssueRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);
    }

    #[test]
    fn issue_request_round_trips_with_all_optional_populated() {
        let mut req = sample_issue_request();
        req.audience.push("https://api2.example".into());
        req.resource.push("https://api.example/users".into());
        let json = serde_json::to_string(&req).unwrap();
        let back: IssueRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);
        assert_eq!(back.audience.len(), 2);
        assert_eq!(back.resource.len(), 2);
    }

    #[test]
    fn issue_response_omits_scope_when_none() {
        let resp = IssueResponse {
            access_token: "tok".into(),
            issued_token_type: "urn:ietf:params:oauth:token-type:access_token".into(),
            token_type: "Bearer".into(),
            expires_in: 3600,
            scope: None,
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(
            !json.contains("scope"),
            "scope MUST be omitted when None: {json}"
        );

        let resp = IssueResponse {
            scope: Some("read:orders".into()),
            ..resp
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"scope\":\"read:orders\""), "{json}");
    }

    #[test]
    fn issue_request_field_names_match_rfc_8693() {
        let req = sample_issue_request();
        let json: serde_json::Value = serde_json::to_value(&req).unwrap();
        let obj = json.as_object().unwrap();
        for required in &[
            "subject_token",
            "subject_token_type",
            "actor_token",
            "actor_token_type",
            "audience",
            "resource",
            "scope",
            "requested_token_type",
        ] {
            assert!(
                obj.contains_key(*required),
                "missing RFC 8693 field `{required}` in JSON: {json}"
            );
        }
    }

    #[test]
    fn version_is_set() {
        assert!(!version().is_empty());
    }

    // ----- Wire parity with ferrousgate's gateway_classify -----

    #[test]
    fn principal_realm_serialises_with_canonical_string_form() {
        let p = Principal {
            id: "customer:alice".into(),
            roles: vec![],
            realm: Realm::Customer,
            delegation_chain: vec![],
        };
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["realm"], "Customer");
    }
}

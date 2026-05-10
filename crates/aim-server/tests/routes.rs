//! End-to-end route tests via `tower::ServiceExt::oneshot`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use aim_core::{
    AimError, MemoryStore, Principal, Realm, StubIssuer, TokenIssuer, TokenVerifier, VerifyRequest,
    VerifyResponse,
};
use aim_server::{router, AppState};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

// ----- Mock verifiers -----

struct AlwaysOk(Principal);

#[async_trait]
impl TokenVerifier for AlwaysOk {
    async fn verify(&self, _req: &VerifyRequest) -> Result<VerifyResponse, AimError> {
        Ok(VerifyResponse {
            principal: self.0.clone(),
        })
    }
    fn name(&self) -> &'static str {
        "always-ok"
    }
}

struct AlwaysVerifyFails;

#[async_trait]
impl TokenVerifier for AlwaysVerifyFails {
    async fn verify(&self, _req: &VerifyRequest) -> Result<VerifyResponse, AimError> {
        Err(AimError::Verify("signature failed".into()))
    }
    fn name(&self) -> &'static str {
        "always-fails"
    }
}

struct StoreOnlyError;

#[async_trait]
impl TokenVerifier for StoreOnlyError {
    async fn verify(&self, _req: &VerifyRequest) -> Result<VerifyResponse, AimError> {
        Err(AimError::Store("backend down".into()))
    }
    fn name(&self) -> &'static str {
        "store-error"
    }
}

fn state_with(verifier: Arc<dyn TokenVerifier>) -> AppState {
    AppState {
        issuer: Arc::new(StubIssuer::new()),
        verifier,
        store: Arc::new(MemoryStore::new()),
        issuer_url: "https://aim.example".to_string(),
        jwks_url: "https://idp.example/jwks.json".to_string(),
    }
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

// ----- Route tests -----

#[tokio::test]
async fn healthz_returns_status_ok() {
    let principal = Principal {
        id: "customer:alice".into(),
        roles: vec![],
        realm: Realm::Customer,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal))));
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "ok");
    assert_eq!(json["issuer"], StubIssuer::new().name());
}

#[tokio::test]
async fn discovery_includes_token_exchange_grant_type() {
    let principal = Principal {
        id: "customer:alice".into(),
        roles: vec![],
        realm: Realm::Customer,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal))));
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/.well-known/aim-configuration")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let grants = json["grant_types_supported"].as_array().unwrap();
    assert!(
        grants
            .iter()
            .any(|g| g.as_str() == Some("urn:ietf:params:oauth:grant-type:token-exchange")),
        "discovery missing token-exchange grant: {json}"
    );
    assert_eq!(json["jwks_uri"], "https://idp.example/jwks.json");
}

#[tokio::test]
async fn verify_returns_principal_on_success() {
    let principal = Principal {
        id: "customer:alice".into(),
        roles: vec!["engineer".into()],
        realm: Realm::Customer,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal.clone()))));
    let body = serde_json::to_vec(&VerifyRequest {
        token: "ignored".into(),
    })
    .unwrap();
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/verify")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["principal"]["id"], "customer:alice");
    assert_eq!(json["principal"]["realm"], "Customer");
}

#[tokio::test]
async fn verify_returns_401_invalid_token_on_signature_failure() {
    let app = router(state_with(Arc::new(AlwaysVerifyFails)));
    let body = serde_json::to_vec(&VerifyRequest {
        token: "ignored".into(),
    })
    .unwrap();
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/verify")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_token");
}

#[tokio::test]
async fn verify_returns_400_invalid_request_on_malformed_json() {
    let principal = Principal {
        id: "x".into(),
        roles: vec![],
        realm: Realm::Anonymous,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal))));
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/verify")
                .header("content-type", "application/json")
                .body(Body::from(b"{not json".as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_request");
}

#[tokio::test]
async fn verify_returns_500_internal_on_non_verify_error() {
    let app = router(state_with(Arc::new(StoreOnlyError)));
    let body = serde_json::to_vec(&VerifyRequest {
        token: "ignored".into(),
    })
    .unwrap();
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/verify")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "internal");
}

#[tokio::test]
async fn issue_returns_501_pointing_at_iter17_for_well_formed_body() {
    let principal = Principal {
        id: "x".into(),
        roles: vec![],
        realm: Realm::Anonymous,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal))));
    let body = br#"{"subject_token":"x","subject_token_type":"y"}"#;
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/issue")
                .header("content-type", "application/json")
                .body(Body::from(body.as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_IMPLEMENTED);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "not_implemented");
    assert_eq!(json["spec"], "docs/specs/iter-17-twn-aim-token-exchange.md");
}

#[tokio::test]
async fn issue_returns_501_even_on_malformed_json() {
    // Spec MUST 9: malformed input still 501s; we don't pretend to validate.
    let principal = Principal {
        id: "x".into(),
        roles: vec![],
        realm: Realm::Anonymous,
        delegation_chain: vec![],
    };
    let app = router(state_with(Arc::new(AlwaysOk(principal))));
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/issue")
                .header("content-type", "application/json")
                .body(Body::from(b"{not json".as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_IMPLEMENTED);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "not_implemented");
}

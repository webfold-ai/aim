//! `aim-wasm` — published as `@sanguinehost/aim` on npm.
//!
//! Verify-only surface (spec MUST 12). Issuing tokens client-side
//! would mean shipping private keys to the browser, which is an
//! anti-pattern; this crate intentionally does not expose `IssueRequest`.
//!
//! The caller fetches the issuer's JWKS over their own HTTP plumbing
//! (browser `fetch`, Workers `fetch`, etc.) and passes the JSON
//! string into [`WasmVerifier::new`]. From there, [`WasmVerifier::verify`]
//! is fully synchronous (modulo the WASM boundary).
//!
//! ## Why we duplicate `Principal` / `Realm` / `DelegationStep`
//!
//! `gateway-classify` pulls in `tree-sitter` → `git2` → `libz-sys`,
//! none of which compile to `wasm32-unknown-unknown`. The wire shape
//! is the contract here — this crate defines a parallel set of types
//! that serialise to the same JSON the resolver crate produces. Tests
//! in iter-16 (and iter-21 conformance tests) ensure parity.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use jsonwebtoken::{decode, decode_header, jwk::JwkSet, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

/// Wire-compatible mirror of `gateway_classify::Realm`. Same enum
/// discriminants and same serialisation. `Default` is `Anonymous`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Realm {
    Customer,
    Operator,
    Agent,
    #[default]
    Anonymous,
}

/// Wire-compatible mirror of `gateway_classify::DelegationStep`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationStep {
    pub principal_id: String,
    pub realm: Realm,
    pub issued_at_unix: u64,
}

/// Wire-compatible mirror of `gateway_classify::Principal`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub id: String,
    pub roles: Vec<String>,
    #[serde(default)]
    pub realm: Realm,
    #[serde(default)]
    pub delegation_chain: Vec<DelegationStep>,
}

/// Wire-compatible mirror of `aim_core::VerifyResponse`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyResponse {
    pub principal: Principal,
}

/// Minimum claim shape the WASM verifier consumes.
#[derive(Debug, Deserialize)]
struct WasmClaims {
    sub: Option<String>,
    #[serde(default)]
    act: Option<serde_json::Value>,
}

/// JWT verifier exported to JavaScript via `wasm-bindgen`.
#[wasm_bindgen]
pub struct WasmVerifier {
    expected_issuer: String,
    jwks: JwkSet,
}

// `wasm-bindgen` requires owned String for the FFI boundary; clippy's
// `needless_pass_by_value` does not apply.
#[allow(clippy::needless_pass_by_value)]
#[wasm_bindgen]
impl WasmVerifier {
    /// Construct a verifier. `jwks_json` is the JWKS payload as a JSON
    /// string; the caller is responsible for fetching it.
    ///
    /// # Errors
    /// Returns `JsError` when `jwks_json` does not parse as a `JWKS`.
    #[wasm_bindgen(constructor)]
    pub fn new(expected_issuer: String, jwks_json: String) -> Result<WasmVerifier, JsError> {
        let jwks: JwkSet = serde_json::from_str(&jwks_json)
            .map_err(|e| JsError::new(&format!("invalid JWKS JSON: {e}")))?;
        Ok(WasmVerifier {
            expected_issuer,
            jwks,
        })
    }

    /// Verify a JWT. Returns the resolved [`VerifyResponse`] as a JSON
    /// string.
    ///
    /// # Errors
    /// Returns `JsError` on signature failure, expired tokens,
    /// mismatched `iss`, missing `kid` / `sub`, etc.
    #[wasm_bindgen(js_name = "verify")]
    pub fn verify(&self, jwt: String) -> Result<String, JsError> {
        let header = decode_header(&jwt).map_err(|e| JsError::new(&format!("header: {e}")))?;
        let kid = header
            .kid
            .ok_or_else(|| JsError::new("missing `kid` header"))?;
        let jwk = self
            .jwks
            .find(&kid)
            .ok_or_else(|| JsError::new("no JWK matches `kid`"))?;
        let key =
            DecodingKey::from_jwk(jwk).map_err(|e| JsError::new(&format!("decoding key: {e}")))?;
        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[self.expected_issuer.as_str()]);
        validation.validate_exp = true;
        validation.set_required_spec_claims(&["exp", "iss", "sub"]);

        let token = decode::<WasmClaims>(&jwt, &key, &validation)
            .map_err(|e| JsError::new(&format!("verify: {e}")))?;
        let claims = token.claims;

        // Mirror gateway-identity-resolver's id-derivation strategy
        // for Logto (most common WASM use-case): `customer:<sub>`.
        // Operators / agents are not expected to verify in the
        // browser; the realm here is a best-effort default.
        let sub = claims.sub.ok_or_else(|| JsError::new("missing `sub`"))?;
        let principal = Principal {
            id: format!("customer:{sub}"),
            roles: vec![],
            realm: Realm::Customer,
            delegation_chain: parse_act_chain(claims.act.as_ref())?,
        };
        let resp = VerifyResponse { principal };
        serde_json::to_string(&resp).map_err(|e| JsError::new(&format!("serialise: {e}")))
    }
}

/// Walk an RFC 8693 `act` chain into a flat [`DelegationStep`] vec
/// (root-first). Same shape as
/// `gateway-identity-resolver::common::parse_act_chain`.
fn parse_act_chain(value: Option<&serde_json::Value>) -> Result<Vec<DelegationStep>, JsError> {
    let mut chain: Vec<DelegationStep> = Vec::new();
    let mut current = value;
    while let Some(node) = current {
        let obj = node
            .as_object()
            .ok_or_else(|| JsError::new("act not an object"))?;
        let sub = obj
            .get("sub")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| JsError::new("missing act.sub"))?
            .to_string();
        let iss = obj
            .get("iss")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let iat = obj
            .get("iat")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let realm = realm_for_issuer(iss);
        chain.push(DelegationStep {
            principal_id: format_chain_id(realm, &sub),
            realm,
            issued_at_unix: iat,
        });
        current = obj.get("act");
    }
    chain.reverse();
    Ok(chain)
}

fn realm_for_issuer(iss: &str) -> Realm {
    let lower = iss.to_ascii_lowercase();
    if lower.contains("zeroid") {
        Realm::Agent
    } else if lower.contains("logto") {
        Realm::Customer
    } else if lower.contains("kanidm") {
        Realm::Operator
    } else {
        Realm::Anonymous
    }
}

fn format_chain_id(realm: Realm, sub: &str) -> String {
    match realm {
        Realm::Customer => format!("customer:{sub}"),
        Realm::Operator => format!("operator:{sub}"),
        Realm::Agent | Realm::Anonymous => sub.to_string(),
    }
}

// ----- Tests -----

#[cfg(all(test, target_arch = "wasm32"))]
mod wasm_tests {
    use super::*;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    fn new_succeeds_with_valid_jwks_json() {
        let body = r#"{"keys":[]}"#;
        let v = WasmVerifier::new("https://logto.example".into(), body.into());
        assert!(v.is_ok());
    }

    #[wasm_bindgen_test]
    fn new_fails_on_malformed_jwks_json() {
        let v = WasmVerifier::new("https://logto.example".into(), "not json".into());
        assert!(v.is_err());
    }

    #[wasm_bindgen_test]
    fn parse_act_chain_two_levels_root_first() {
        let val: serde_json::Value = serde_json::from_str(
            r#"{"iss":"https://kanidm.example","sub":"bob","iat":1,"act":{"iss":"https://logto.example","sub":"alice","iat":2}}"#,
        )
        .unwrap();
        let chain = super::parse_act_chain(Some(&val)).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].principal_id, "customer:alice");
        assert_eq!(chain[0].realm, Realm::Customer);
        assert_eq!(chain[1].principal_id, "operator:bob");
        assert_eq!(chain[1].realm, Realm::Operator);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod native_tests {
    use super::*;

    #[test]
    fn new_succeeds_with_empty_jwks_json() {
        let body = r#"{"keys":[]}"#;
        let v = WasmVerifier::new("https://logto.example".into(), body.into());
        assert!(v.is_ok());
    }

    #[test]
    fn parse_act_chain_two_levels_root_first() {
        let val: serde_json::Value = serde_json::from_str(
            r#"{"iss":"https://kanidm.example","sub":"bob","iat":1,"act":{"iss":"https://logto.example","sub":"alice","iat":2}}"#,
        )
        .unwrap();
        let chain = parse_act_chain(Some(&val)).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].principal_id, "customer:alice");
        assert_eq!(chain[0].realm, Realm::Customer);
        assert_eq!(chain[1].principal_id, "operator:bob");
        assert_eq!(chain[1].realm, Realm::Operator);
    }

    #[test]
    fn principal_serialises_with_realm_string_form() {
        // Wire parity with gateway-classify: Realm::Customer ⇒ "Customer".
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

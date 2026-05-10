//! Wire types for the iter-16 surface. Field names follow RFC 8693
//! §2.1 / §2.2.1 verbatim so iter-17's `RfcExchangeIssuer` drops in
//! without a wire migration. (Spec MUST 15.)

use crate::Principal;
use serde::{Deserialize, Serialize};

/// A request to issue a new agent token. Mirrors the parameters of
/// `urn:ietf:params:oauth:grant-type:token-exchange` — iter-16 does
/// not honour them (the issuer stubs to `NotImplemented`), but
/// iter-17 reads the same struct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRequest {
    /// REQUIRED. The principal whose authority is being exercised.
    pub subject_token: String,

    /// REQUIRED. Token-type URI per RFC 8693 §3 (e.g.
    /// `urn:ietf:params:oauth:token-type:jwt`).
    pub subject_token_type: String,

    /// OPTIONAL. The acting party's token. Required for true
    /// delegation; absent for impersonation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_token: Option<String>,

    /// CONDITIONAL. REQUIRED when `actor_token` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_token_type: Option<String>,

    /// OPTIONAL. Logical name(s) of the target service.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audience: Vec<String>,

    /// OPTIONAL. Resource URI(s) per RFC 8693 §2.1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource: Vec<String>,

    /// OPTIONAL. Space-delimited scope string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,

    /// OPTIONAL. Requested output token-type URI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_token_type: Option<String>,
}

/// Successful issuance response. Field names match RFC 8693 §2.2.1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueResponse {
    pub access_token: String,
    pub issued_token_type: String,
    pub token_type: String,
    pub expires_in: u64,

    /// Echoed only when present; spec MUST 10 (test plan).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Request body for the `/verify` endpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyRequest {
    pub token: String,
}

/// Response body for the `/verify` endpoint — wraps the resolved
/// [`Principal`] so frontends can read realm + delegation chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyResponse {
    pub principal: Principal,
}

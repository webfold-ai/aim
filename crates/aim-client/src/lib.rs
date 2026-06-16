//! `aim-client` — HTTP client for an AIM server.
//!
//! Wraps the routes documented in `aim-server`:
//!
//! | Method | Path | Method on [`Client`] |
//! |---|---|---|
//! | GET  | `/healthz`                            | [`Client::healthz`] |
//! | GET  | `/readyz`                             | [`Client::readyz`] |
//! | GET  | `/.well-known/openid-configuration`   | [`Client::discovery`] |
//! | GET  | `/.well-known/jwks.json`              | [`Client::jwks`] |
//! | POST | `/agents/{id}/tokens`                 | [`Client::issue_agent_token`] |
//! | POST | `/oauth/token`                        | [`Client::exchange`] |
//! | POST | `/verify`                             | [`Client::verify`] |
//!
//! Reuses [`aim_core::Realm`], [`aim_core::DelegationStep`],
//! [`aim_core::Jwks`] etc. so callers don't redefine wire shapes.
//!
//! ## Usage
//!
//! ```no_run
//! use aim_client::Client;
//!
//! # async fn example() -> Result<(), aim_client::ClientError> {
//! let client = Client::new("https://aim.example")?;
//! client.healthz().await?;
//!
//! let exchange = client
//!     .exchange()
//!     .subject_token("eyJ…")
//!     .actor_token("eyJ…")
//!     .audience("https://gateway.example")
//!     .idempotency_key("op-42")
//!     .send()
//!     .await?;
//! println!("got token {}", exchange.access_token);
//! # Ok(())
//! # }
//! ```

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements, clippy::panic))]

use aim_core::{DelegationStep, Jwks, Realm};
use reqwest::{header, Client as HttpClient, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;

/// AIM RFC 8693 token-exchange grant type.
///
/// Re-exported so callers don't depend on `aim-broker` (server-side).
pub const TOKEN_EXCHANGE_GRANT: &str = "urn:ietf:params:oauth:grant-type:token-exchange";

/// JWT token type identifier (RFC 8693 §3).
pub const JWT_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:jwt";

const USER_AGENT: &str = concat!("aim-client/", env!("CARGO_PKG_VERSION"));
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// Errors returned by the client.
#[derive(Debug, Error)]
pub enum ClientError {
    /// The AIM URL passed to [`Client::new`] was not a valid URL.
    #[error("invalid AIM base URL: {0}")]
    InvalidBaseUrl(String),

    /// The underlying HTTP transport failed (DNS, TLS, connection, etc).
    #[error("HTTP transport error: {0}")]
    Transport(#[from] reqwest::Error),

    /// Failed to build the URL for a request.
    #[error("URL build error: {0}")]
    UrlBuild(#[from] url::ParseError),

    /// The server returned an OAuth-style error payload (RFC 6749 §5.2
    /// — `{"error": "...", "error_description": "..."}` or AIM's
    /// equivalent for non-OAuth endpoints).
    #[error("AIM error {status}: {code} — {description}")]
    Api {
        status: u16,
        code: String,
        description: String,
    },

    /// The response body wasn't the JSON shape we expected.
    #[error("malformed response from AIM: {0}")]
    MalformedResponse(String),

    /// The server returned 429 Too Many Requests; respect `Retry-After`.
    #[error("rate limited; retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },

    /// The agent id passed to [`Client::issue_agent_token`] was not a
    /// `spiffe://` URI (the server rejects anything else).
    #[error("agent id must be a `spiffe://` URI; got `{0}`")]
    InvalidSpiffeId(String),

    /// A required field was missing when building a request via the
    /// fluent builders.
    #[error("missing required field: {0}")]
    MissingField(&'static str),
}

/// HTTP client for an AIM server.
///
/// Cheap to clone — wraps an `Arc<reqwest::Client>` internally.
#[derive(Clone, Debug)]
pub struct Client {
    base_url: Url,
    http: HttpClient,
}

impl Client {
    /// Construct a client against `base_url` (e.g. `https://aim.example`).
    ///
    /// Trailing slashes are normalised. Uses sensible defaults: 15s
    /// timeout, gzip, rustls.
    ///
    /// # Errors
    /// [`ClientError::InvalidBaseUrl`] if `base_url` does not parse,
    /// [`ClientError::Transport`] if the underlying HTTP client cannot
    /// be built (TLS root failure, etc.).
    pub fn new(base_url: impl AsRef<str>) -> Result<Self, ClientError> {
        let raw = base_url.as_ref().trim_end_matches('/');
        let base_url = Url::parse(raw)
            .map_err(|e| ClientError::InvalidBaseUrl(format!("{raw}: {e}")))?;
        let http = HttpClient::builder()
            .user_agent(USER_AGENT)
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .map_err(ClientError::Transport)?;
        Ok(Self { base_url, http })
    }

    /// Construct a client with a pre-built [`reqwest::Client`] — useful
    /// for custom TLS roots, proxies, or shared connection pools.
    ///
    /// # Errors
    /// [`ClientError::InvalidBaseUrl`] if `base_url` does not parse.
    pub fn with_http_client(
        base_url: impl AsRef<str>,
        http: HttpClient,
    ) -> Result<Self, ClientError> {
        let raw = base_url.as_ref().trim_end_matches('/');
        let base_url = Url::parse(raw)
            .map_err(|e| ClientError::InvalidBaseUrl(format!("{raw}: {e}")))?;
        Ok(Self { base_url, http })
    }

    /// The base URL the client points at.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    fn join(&self, path: &str) -> Result<Url, ClientError> {
        // `Url::join` requires the base to end with `/` to preserve the
        // base path. Our base never has a path component in normal use
        // (a hostname), but be defensive.
        let mut base = self.base_url.clone();
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let relative = path.trim_start_matches('/');
        Ok(base.join(relative)?)
    }

    // ───────────────────────────── /healthz ────────────────────────

    /// `GET /healthz` — liveness probe.
    ///
    /// # Errors
    /// See [`ClientError`] — transport, API, or rate-limit failure.
    pub async fn healthz(&self) -> Result<(), ClientError> {
        let url = self.join("/healthz")?;
        let resp = self.http.get(url).send().await?;
        ok_or_error(resp).await?;
        Ok(())
    }

    // ───────────────────────────── /readyz ─────────────────────────

    /// `GET /readyz` — readiness probe. Returns the parsed body.
    ///
    /// # Errors
    /// See [`ClientError`] — transport, API, or rate-limit failure.
    pub async fn readyz(&self) -> Result<ReadyResponse, ClientError> {
        let url = self.join("/readyz")?;
        let resp = self.http.get(url).send().await?;
        let resp = ok_or_error(resp).await?;
        json(resp).await
    }

    // ─────────────────── /.well-known/openid-configuration ─────────

    /// `GET /.well-known/openid-configuration` — RFC 8414 discovery.
    ///
    /// # Errors
    /// See [`ClientError`] — transport, API, or rate-limit failure.
    pub async fn discovery(&self) -> Result<DiscoveryDocument, ClientError> {
        let url = self.join("/.well-known/openid-configuration")?;
        let resp = self.http.get(url).send().await?;
        let resp = ok_or_error(resp).await?;
        json(resp).await
    }

    // ──────────────────── /.well-known/jwks.json ───────────────────

    /// `GET /.well-known/jwks.json` — the active keyset.
    ///
    /// # Errors
    /// See [`ClientError`] — transport, API, or rate-limit failure.
    pub async fn jwks(&self) -> Result<Jwks, ClientError> {
        let url = self.join("/.well-known/jwks.json")?;
        let resp = self.http.get(url).send().await?;
        let resp = ok_or_error(resp).await?;
        json(resp).await
    }

    // ────────────────────── /agents/{id}/tokens ────────────────────

    /// Mint a new agent token. The `agent_id` must be a `spiffe://` URI.
    ///
    /// The Phase-2 server checks the caller via the `X-Caller-Realm` /
    /// `X-Caller-Id` headers; in v0.1.0 deployments this route is
    /// mesh-only.
    pub fn issue_agent_token(&self, agent_id: impl Into<String>) -> IssueBuilder<'_> {
        IssueBuilder {
            client: self,
            agent_id: agent_id.into(),
            body: IssueAgentBody::default(),
            caller_realm: None,
            caller_id: None,
        }
    }

    // ──────────────────────── /oauth/token ─────────────────────────

    /// Build a token-exchange request.
    #[must_use]
    pub fn exchange(&self) -> ExchangeBuilder<'_> {
        ExchangeBuilder {
            client: self,
            form: ExchangeForm::default(),
            idempotency_key: None,
        }
    }

    // ─────────────────────────── /verify ───────────────────────────

    /// `POST /verify` — convenience endpoint for callers without their
    /// own JWT verifier. Returns a [`VerifyOutcome`] regardless of
    /// whether the token is valid (introspection-style; see
    /// [`VerifyOutcome::Valid`] / [`VerifyOutcome::Invalid`]).
    ///
    /// # Errors
    /// See [`ClientError`] — transport, API, malformed-response, or
    /// rate-limit failure. Token-invalid is *not* an error — it is
    /// returned as [`VerifyOutcome::Invalid`].
    pub async fn verify(
        &self,
        token: impl Into<String>,
        expected_audience: impl Into<String>,
    ) -> Result<VerifyOutcome, ClientError> {
        let url = self.join("/verify")?;
        let body = VerifyBody {
            token: token.into(),
            expected_audience: expected_audience.into(),
        };
        let resp = self.http.post(url).json(&body).send().await?;
        let resp = ok_or_error(resp).await?;
        let raw: VerifyRaw = json(resp).await?;
        Ok(if raw.valid {
            VerifyOutcome::Valid {
                principal: raw.principal.ok_or_else(|| {
                    ClientError::MalformedResponse(
                        "verify(valid=true) missing principal".to_string(),
                    )
                })?,
            }
        } else {
            VerifyOutcome::Invalid {
                error: raw.error.unwrap_or_default(),
                error_description: raw.error_description.unwrap_or_default(),
            }
        })
    }
}

// ─────────────────────────── builders ──────────────────────────────

/// Fluent builder for [`Client::issue_agent_token`].
pub struct IssueBuilder<'a> {
    client: &'a Client,
    agent_id: String,
    body: IssueAgentBody,
    caller_realm: Option<Realm>,
    caller_id: Option<String>,
}

impl IssueBuilder<'_> {
    /// Audience(s) the token is bound to. Required, non-empty.
    #[must_use]
    pub fn audience(mut self, aud: impl Into<String>) -> Self {
        self.body.aud.push(aud.into());
        self
    }

    /// Replace all audiences with a vector.
    #[must_use]
    pub fn audiences(mut self, aud: Vec<String>) -> Self {
        self.body.aud = aud;
        self
    }

    /// Optional space-delimited scope (OAuth 2.0 §3.3).
    #[must_use]
    pub fn scope(mut self, scope: impl Into<String>) -> Self {
        self.body.scope = Some(scope.into());
        self
    }

    /// Requested TTL in seconds. The server caps this at the issuer's
    /// max (default 300).
    #[must_use]
    pub const fn ttl_secs(mut self, ttl_secs: u64) -> Self {
        self.body.ttl_secs = ttl_secs;
        self
    }

    /// Pre-authorise a `may_act` actor (RFC 8693 §4.4).
    #[must_use]
    pub fn may_act(mut self, sub: impl Into<String>, iss: Option<String>) -> Self {
        self.body.may_act = Some(MayActBody {
            sub: sub.into(),
            iss,
        });
        self
    }

    /// Set the `X-Caller-Realm` header (Phase-2 mesh-local auth).
    #[must_use]
    pub const fn caller_realm(mut self, realm: Realm) -> Self {
        self.caller_realm = Some(realm);
        self
    }

    /// Set the `X-Caller-Id` header (Phase-2 mesh-local auth).
    #[must_use]
    pub fn caller_id(mut self, id: impl Into<String>) -> Self {
        self.caller_id = Some(id.into());
        self
    }

    /// Issue the request.
    ///
    /// # Errors
    /// [`ClientError::InvalidSpiffeId`] / [`ClientError::MissingField`]
    /// for builder-validation failures; otherwise see [`ClientError`].
    pub async fn send(self) -> Result<IssueAgentResponse, ClientError> {
        if !self.agent_id.starts_with("spiffe://") {
            return Err(ClientError::InvalidSpiffeId(self.agent_id));
        }
        if self.body.aud.is_empty() {
            return Err(ClientError::MissingField("audience"));
        }
        let caller_realm = self
            .caller_realm
            .ok_or(ClientError::MissingField("caller_realm"))?;
        let caller_id = self.caller_id.ok_or(ClientError::MissingField("caller_id"))?;

        let path = format!("/agents/{}/tokens", percent_encode_segment(&self.agent_id));
        let url = self.client.join(&path)?;
        let realm_str = match caller_realm {
            Realm::Customer => "Customer",
            Realm::Operator => "Operator",
            Realm::Agent => "Agent",
            Realm::Anonymous => "Anonymous",
        };
        let resp = self
            .client
            .http
            .post(url)
            .header("x-caller-realm", realm_str)
            .header("x-caller-id", caller_id)
            .json(&self.body)
            .send()
            .await?;
        let resp = ok_or_error(resp).await?;
        json(resp).await
    }
}

/// Fluent builder for [`Client::exchange`].
pub struct ExchangeBuilder<'a> {
    client: &'a Client,
    form: ExchangeForm,
    idempotency_key: Option<String>,
}

impl ExchangeBuilder<'_> {
    /// Subject token (RFC 8693 §2.1).
    #[must_use]
    pub fn subject_token(mut self, token: impl Into<String>) -> Self {
        self.form.subject_token = token.into();
        self
    }

    /// Subject token type. Defaults to [`JWT_TOKEN_TYPE`].
    #[must_use]
    pub fn subject_token_type(mut self, ty: impl Into<String>) -> Self {
        self.form.subject_token_type = ty.into();
        self
    }

    /// Actor token (RFC 8693 §2.1) — required for agent-realm exchanges.
    #[must_use]
    pub fn actor_token(mut self, token: impl Into<String>) -> Self {
        self.form.actor_token = Some(token.into());
        self
    }

    /// Actor token type. Defaults to [`JWT_TOKEN_TYPE`].
    #[must_use]
    pub fn actor_token_type(mut self, ty: impl Into<String>) -> Self {
        self.form.actor_token_type = Some(ty.into());
        self
    }

    /// Append a single audience.
    #[must_use]
    pub fn audience(mut self, aud: impl Into<String>) -> Self {
        if !self.form.audience.is_empty() {
            self.form.audience.push(',');
        }
        self.form.audience.push_str(&aud.into());
        self
    }

    /// Replace audiences with a comma-joined list.
    #[must_use]
    pub fn audiences(mut self, aud: &[impl AsRef<str>]) -> Self {
        self.form.audience = aud
            .iter()
            .map(|s| s.as_ref().to_string())
            .collect::<Vec<_>>()
            .join(",");
        self
    }

    /// `resource` parameter (RFC 8693 §2.1).
    #[must_use]
    pub fn resource(mut self, resource: impl Into<String>) -> Self {
        self.form.resource = Some(resource.into());
        self
    }

    /// Optional space-delimited scope.
    #[must_use]
    pub fn scope(mut self, scope: impl Into<String>) -> Self {
        self.form.scope = Some(scope.into());
        self
    }

    /// Override `requested_token_type` (defaults server-side to JWT).
    #[must_use]
    pub fn requested_token_type(mut self, ty: impl Into<String>) -> Self {
        self.form.requested_token_type = Some(ty.into());
        self
    }

    /// Idempotency-Key header (mandatory per iter-17a §rec-4).
    #[must_use]
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    /// Send the exchange.
    ///
    /// # Errors
    /// [`ClientError::MissingField`] for builder-validation failures;
    /// otherwise see [`ClientError`].
    pub async fn send(self) -> Result<ExchangeResponse, ClientError> {
        if self.form.subject_token.is_empty() {
            return Err(ClientError::MissingField("subject_token"));
        }
        if self.form.audience.is_empty() {
            return Err(ClientError::MissingField("audience"));
        }
        let idem = self
            .idempotency_key
            .ok_or(ClientError::MissingField("idempotency_key"))?;

        let mut form = self.form;
        // Defaults the server expects but we don't make callers spell out.
        if form.grant_type.is_empty() {
            form.grant_type = TOKEN_EXCHANGE_GRANT.to_string();
        }
        if form.subject_token_type.is_empty() {
            form.subject_token_type = JWT_TOKEN_TYPE.to_string();
        }
        if form.actor_token.is_some() && form.actor_token_type.is_none() {
            form.actor_token_type = Some(JWT_TOKEN_TYPE.to_string());
        }

        let url = self.client.join("/oauth/token")?;
        let body = serde_urlencoded::to_string(&form).map_err(|e| {
            ClientError::MalformedResponse(format!("urlencode: {e}"))
        })?;
        let resp = self
            .client
            .http
            .post(url)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("idempotency-key", idem)
            .body(body)
            .send()
            .await?;
        let resp = ok_or_error(resp).await?;
        json(resp).await
    }
}

// ───────────────────────────── DTOs ────────────────────────────────

/// `GET /readyz` response.
#[derive(Clone, Debug, Deserialize)]
pub struct ReadyResponse {
    pub ready: bool,
    pub key_store: String,
    pub db: String,
}

/// OIDC discovery document subset.
#[derive(Clone, Debug, Deserialize)]
pub struct DiscoveryDocument {
    pub issuer: String,
    pub jwks_uri: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub grant_types_supported: Vec<String>,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
    #[serde(default)]
    pub response_types_supported: Vec<String>,
    #[serde(default)]
    pub subject_types_supported: Vec<String>,
    #[serde(default)]
    pub id_token_signing_alg_values_supported: Vec<String>,
    #[serde(default)]
    pub token_endpoint_auth_signing_alg_values_supported: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
struct IssueAgentBody {
    aud: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
    #[serde(skip_serializing_if = "is_zero_ttl")]
    ttl_secs: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    may_act: Option<MayActBody>,
}

// serde's `skip_serializing_if` requires `fn(&T) -> bool`.
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_ttl(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Serialize)]
struct MayActBody {
    sub: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    iss: Option<String>,
}

/// `POST /agents/{id}/tokens` response.
#[derive(Clone, Debug, Deserialize)]
pub struct IssueAgentResponse {
    pub jwt: String,
    pub kid: String,
    pub jti: String,
    pub expires_at_unix: u64,
}

#[derive(Debug, Default, Serialize)]
struct ExchangeForm {
    grant_type: String,
    subject_token: String,
    subject_token_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor_token_type: Option<String>,
    audience: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    resource: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requested_token_type: Option<String>,
}

/// `POST /oauth/token` (token-exchange) response — RFC 8693 §2.2.
#[derive(Clone, Debug, Deserialize)]
pub struct ExchangeResponse {
    pub access_token: String,
    pub issued_token_type: String,
    pub token_type: String,
    pub expires_in: u64,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Serialize)]
struct VerifyBody {
    token: String,
    expected_audience: String,
}

/// Result of [`Client::verify`].
#[derive(Clone, Debug)]
pub enum VerifyOutcome {
    /// The token verified successfully.
    Valid { principal: Principal },
    /// The token did not verify; `error` is one of the wire codes
    /// (`audience_mismatch`, `expired`, `issuer_mismatch`, …).
    Invalid {
        error: String,
        error_description: String,
    },
}

/// Resolved principal from [`Client::verify`]. Mirrors the server's
/// `PrincipalView`.
#[derive(Clone, Debug, Deserialize)]
pub struct Principal {
    pub id: String,
    pub realm: Realm,
    pub delegation_chain: Vec<DelegationStep>,
    pub scopes: Vec<String>,
}

#[derive(Deserialize)]
struct VerifyRaw {
    valid: bool,
    #[serde(default)]
    principal: Option<Principal>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

// ───────────────────────── helpers ─────────────────────────────────

#[derive(Deserialize)]
struct ApiError {
    error: String,
    #[serde(default)]
    error_description: String,
}

async fn ok_or_error(resp: Response) -> Result<Response, ClientError> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        let retry_after_secs = resp
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        return Err(ClientError::RateLimited { retry_after_secs });
    }
    let body = resp.text().await.unwrap_or_default();
    if let Ok(api) = serde_json::from_str::<ApiError>(&body) {
        return Err(ClientError::Api {
            status: status.as_u16(),
            code: api.error,
            description: api.error_description,
        });
    }
    Err(ClientError::Api {
        status: status.as_u16(),
        code: "unknown".to_string(),
        description: body,
    })
}

async fn json<T: for<'de> Deserialize<'de>>(resp: Response) -> Result<T, ClientError> {
    let bytes = resp.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|e| ClientError::MalformedResponse(e.to_string()))
}

/// Percent-encode a SPIFFE URI for use as a path segment. The server's
/// router matches `/agents/{id}/tokens` so we need to keep `/`s in the
/// id from breaking the route; the standard "path segment" set excludes
/// `/`, `:`, and `?`. `url::Url::join` doesn't help — we're building
/// the path manually.
fn percent_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~' => out.push(byte as char),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client(base: &str) -> Client {
        Client::new(base).unwrap()
    }

    #[tokio::test]
    async fn healthz_ok() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/healthz"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok\n"))
            .expect(1)
            .mount(&server)
            .await;
        client(&server.uri()).healthz().await.unwrap();
    }

    #[tokio::test]
    async fn healthz_503_surfaces_api_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/healthz"))
            .respond_with(ResponseTemplate::new(503).set_body_string("dead"))
            .mount(&server)
            .await;
        let err = client(&server.uri()).healthz().await.unwrap_err();
        match err {
            ClientError::Api { status, .. } => assert_eq!(status, 503),
            other => panic!("expected Api error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn discovery_parses() {
        let server = MockServer::start().await;
        let body = serde_json::json!({
            "issuer": "https://aim.example",
            "jwks_uri": "https://aim.example/.well-known/jwks.json",
            "token_endpoint": "https://aim.example/oauth/token",
            "grant_types_supported": [TOKEN_EXCHANGE_GRANT],
            "token_endpoint_auth_methods_supported": ["none"],
            "response_types_supported": ["token"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["ES256"],
            "token_endpoint_auth_signing_alg_values_supported": ["ES256"],
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let doc = client(&server.uri()).discovery().await.unwrap();
        assert_eq!(doc.issuer, "https://aim.example");
        assert!(doc.grant_types_supported.iter().any(|g| g == TOKEN_EXCHANGE_GRANT));
    }

    #[tokio::test]
    async fn issue_token_minimal_path() {
        let server = MockServer::start().await;
        let resp = serde_json::json!({
            "jwt": "eyJhbGciOiJFUzI1NiJ9.x.y",
            "kid": "k1",
            "jti": "01H...",
            "expires_at_unix": 1_700_000_000_u64
        });
        Mock::given(method("POST"))
            .and(path("/agents/spiffe%3A%2F%2Ftas%2Fagent%2F1/tokens"))
            .and(header("x-caller-realm", "Operator"))
            .and(header("x-caller-id", "operator:alice"))
            .respond_with(ResponseTemplate::new(200).set_body_json(resp))
            .expect(1)
            .mount(&server)
            .await;
        let out = client(&server.uri())
            .issue_agent_token("spiffe://tas/agent/1")
            .audience("https://gw.example")
            .scope("hosting.read")
            .ttl_secs(120)
            .caller_realm(Realm::Operator)
            .caller_id("operator:alice")
            .send()
            .await
            .unwrap();
        assert_eq!(out.kid, "k1");
    }

    #[tokio::test]
    async fn issue_token_rejects_non_spiffe_id_locally() {
        let server = MockServer::start().await;
        // No mock — we want to assert we don't even hit the network.
        let err = client(&server.uri())
            .issue_agent_token("not-a-spiffe")
            .audience("https://gw.example")
            .caller_realm(Realm::Operator)
            .caller_id("op:1")
            .send()
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::InvalidSpiffeId(_)));
    }

    #[tokio::test]
    async fn exchange_happy_path() {
        let server = MockServer::start().await;
        let resp = serde_json::json!({
            "access_token": "eyJ.x.y",
            "issued_token_type": JWT_TOKEN_TYPE,
            "token_type": "Bearer",
            "expires_in": 300_u64,
            "scope": "hosting.read"
        });
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .and(header("idempotency-key", "op-42"))
            .and(header("content-type", "application/x-www-form-urlencoded"))
            .respond_with(ResponseTemplate::new(200).set_body_json(resp))
            .expect(1)
            .mount(&server)
            .await;
        let out = client(&server.uri())
            .exchange()
            .subject_token("eyJ.sub")
            .actor_token("eyJ.act")
            .audience("https://gw.example")
            .scope("hosting.read")
            .idempotency_key("op-42")
            .send()
            .await
            .unwrap();
        assert_eq!(out.access_token, "eyJ.x.y");
        assert_eq!(out.token_type, "Bearer");
    }

    #[tokio::test]
    async fn exchange_missing_idempotency_key_is_local_error() {
        let server = MockServer::start().await;
        let err = client(&server.uri())
            .exchange()
            .subject_token("eyJ")
            .audience("https://gw.example")
            .send()
            .await
            .unwrap_err();
        assert!(
            matches!(err, ClientError::MissingField("idempotency_key")),
            "got {err:?}"
        );
    }

    #[tokio::test]
    async fn exchange_429_surfaces_rate_limited() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "42")
                    .set_body_json(serde_json::json!({"error":"slow_down","error_description":"x"})),
            )
            .mount(&server)
            .await;
        let err = client(&server.uri())
            .exchange()
            .subject_token("eyJ")
            .audience("https://gw")
            .idempotency_key("k")
            .send()
            .await
            .unwrap_err();
        match err {
            ClientError::RateLimited { retry_after_secs } => assert_eq!(retry_after_secs, 42),
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn exchange_oauth_error_surfaces_api() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "invalid_grant",
                "error_description": "subject_token signature is invalid"
            })))
            .mount(&server)
            .await;
        let err = client(&server.uri())
            .exchange()
            .subject_token("eyJ.bad")
            .audience("https://gw")
            .idempotency_key("k")
            .send()
            .await
            .unwrap_err();
        match err {
            ClientError::Api { status, code, description } => {
                assert_eq!(status, 400);
                assert_eq!(code, "invalid_grant");
                assert!(description.contains("signature"));
            }
            other => panic!("expected Api, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn verify_valid_branch() {
        let server = MockServer::start().await;
        let body = serde_json::json!({
            "valid": true,
            "principal": {
                "id": "spiffe://x/agent/1",
                "realm": "Agent",
                "delegation_chain": [
                    {"principal_id": "spiffe://x/agent/1", "realm": "Agent", "issued_at_unix": 1_700_000_000_u64}
                ],
                "scopes": ["hosting.read"]
            }
        });
        Mock::given(method("POST"))
            .and(path("/verify"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let out = client(&server.uri())
            .verify("eyJ", "https://gw")
            .await
            .unwrap();
        match out {
            VerifyOutcome::Valid { principal } => {
                assert_eq!(principal.realm, Realm::Agent);
                assert_eq!(principal.scopes, vec!["hosting.read"]);
            }
            VerifyOutcome::Invalid { .. } => panic!("expected Valid"),
        }
    }

    #[tokio::test]
    async fn verify_invalid_branch() {
        let server = MockServer::start().await;
        let body = serde_json::json!({
            "valid": false,
            "error": "audience_mismatch",
            "error_description": "token aud does not match expected_audience"
        });
        Mock::given(method("POST"))
            .and(path("/verify"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let out = client(&server.uri())
            .verify("eyJ", "https://gw")
            .await
            .unwrap();
        match out {
            VerifyOutcome::Invalid { error, .. } => assert_eq!(error, "audience_mismatch"),
            VerifyOutcome::Valid { .. } => panic!("expected Invalid"),
        }
    }

    #[tokio::test]
    async fn base_url_with_trailing_slash_normalised() {
        // wiremock's URI never has a trailing slash; the constructor
        // must accept both.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/healthz"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let base_with_slash = format!("{}/", server.uri());
        Client::new(&base_with_slash).unwrap().healthz().await.unwrap();
    }

    #[test]
    fn percent_encode_segment_handles_spiffe_uri() {
        let s = percent_encode_segment("spiffe://tas/agent/1");
        assert_eq!(s, "spiffe%3A%2F%2Ftas%2Fagent%2F1");
    }

    #[test]
    fn invalid_base_url_reported() {
        let err = Client::new("not a url").unwrap_err();
        assert!(matches!(err, ClientError::InvalidBaseUrl(_)));
    }
}

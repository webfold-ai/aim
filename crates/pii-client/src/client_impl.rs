//! Async `Client` — the default reqwest-backed transport.

use std::time::Duration;

use pii_core::{RedactRequest, RedactResponse};
use url::Url;

use crate::{HEALTHZ_PATH, REDACT_PATH};

/// Errors returned by [`Client`] calls.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The base URL passed to [`Client::new`] was not a valid absolute URL.
    #[error("invalid base URL {url:?}: {source}")]
    InvalidUrl {
        url: String,
        #[source]
        source: url::ParseError,
    },
    /// Transport-layer failure (DNS, TCP, TLS, connection reset, decoding the
    /// JSON body, …).
    #[error("transport error: {0}")]
    Transport(#[from] reqwest::Error),
    /// The server returned a non-2xx status. The body is captured verbatim
    /// (lossy UTF-8) so the caller can surface it in logs or to the user.
    #[error("server returned {status}: {body}")]
    Status { status: u16, body: String },
}

/// Async HTTP client for `pii-svc`.
///
/// Cheap to clone — the inner [`reqwest::Client`] uses an [`Arc`]-style
/// connection pool internally. Build one at startup and share it.
///
/// [`Arc`]: std::sync::Arc
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    token: Option<String>,
}

impl Client {
    /// Build a client against `base_url` (e.g. `"http://127.0.0.1:7780"`).
    ///
    /// Uses [`reqwest::Client::default`] under the hood. Use
    /// [`Client::with_http`] to override (custom timeouts, proxy, mTLS, …).
    pub fn new(base_url: impl AsRef<str>) -> Result<Self, Error> {
        let base = parse_base(base_url.as_ref())?;
        Ok(Self {
            http: reqwest::Client::new(),
            base,
            token: None,
        })
    }

    /// Build a client with a pre-configured [`reqwest::Client`] — for custom
    /// timeouts, proxies, or mTLS material.
    pub fn with_http_client(
        base_url: impl AsRef<str>,
        http: reqwest::Client,
    ) -> Result<Self, Error> {
        let base = parse_base(base_url.as_ref())?;
        Ok(Self {
            http,
            base,
            token: None,
        })
    }

    /// Replace the inner [`reqwest::Client`] on an existing client.
    #[must_use]
    pub fn with_http(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    /// Attach a bearer token. Required when the server has `PII_SVC_TOKEN` set.
    ///
    /// Accepts an `Option<impl Into<String>>` so callers can wire env-derived
    /// tokens through directly:
    ///
    /// ```no_run
    /// # use pii_client::Client;
    /// let client = Client::new("http://127.0.0.1:7780")?
    ///     .with_token(std::env::var("PII_SVC_TOKEN").ok());
    /// # Ok::<_, pii_client::Error>(())
    /// ```
    ///
    /// Passing `None` clears any previously-set token.
    #[must_use]
    pub fn with_token<S: Into<String>>(mut self, token: Option<S>) -> Self {
        self.token = token.map(Into::into).filter(|t| !t.is_empty());
        self
    }

    /// Set a per-request timeout by reconfiguring the inner [`reqwest::Client`].
    ///
    /// For finer control (connect timeout, pool idle, …) build the
    /// [`reqwest::Client`] yourself and pass it to
    /// [`Client::with_http_client`] or [`Client::with_http`].
    pub fn with_timeout(self, timeout: Duration) -> Result<Self, Error> {
        let http = reqwest::Client::builder().timeout(timeout).build()?;
        Ok(self.with_http(http))
    }

    /// `GET /healthz` — returns `Ok(())` on `200 OK`.
    pub async fn healthz(&self) -> Result<(), Error> {
        let url = join(&self.base, HEALTHZ_PATH);
        let resp = self.http.get(url).send().await?;
        ensure_ok(resp).await.map(drop)
    }

    /// `POST /redact` — send `text`, get back the redacted text + findings.
    pub async fn redact(&self, text: impl Into<String>) -> Result<RedactResponse, Error> {
        let req = RedactRequest { text: text.into() };
        self.redact_request(&req).await
    }

    /// `POST /redact` with a pre-built request body. Useful when the caller is
    /// composing the request from a parsed structure (e.g. forwarding from
    /// another service) and already has a [`RedactRequest`] on hand.
    pub async fn redact_request(&self, req: &RedactRequest) -> Result<RedactResponse, Error> {
        let url = join(&self.base, REDACT_PATH);
        let mut http = self.http.post(url).json(req);
        if let Some(t) = &self.token {
            http = http.bearer_auth(t);
        }
        let resp = ensure_ok(http.send().await?).await?;
        Ok(resp.json::<RedactResponse>().await?)
    }
}

fn parse_base(s: &str) -> Result<Url, Error> {
    let mut u = Url::parse(s).map_err(|source| Error::InvalidUrl {
        url: s.to_owned(),
        source,
    })?;
    // Normalise: ensure the base path ends with `/` so `Url::join` doesn't
    // chop the last segment when the caller passes `http://host:7780`.
    if !u.path().ends_with('/') {
        let p = format!("{}/", u.path());
        u.set_path(&p);
    }
    Ok(u)
}

fn join(base: &Url, segment: &str) -> Url {
    // Both `base` and `segment` are statically well-formed (base is normalised
    // above; segment is one of the `*_PATH` consts). Unwrap is unreachable.
    base.join(segment).unwrap_or_else(|_| base.clone())
}

async fn ensure_ok(resp: reqwest::Response) -> Result<reqwest::Response, Error> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    Err(Error::Status { status, body })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn base_url_must_be_absolute() {
        let err = Client::new("not-a-url").unwrap_err();
        assert!(matches!(err, Error::InvalidUrl { .. }));
    }

    #[test]
    fn base_url_normalises_trailing_slash() {
        let c = Client::new("http://example:7780").unwrap();
        assert_eq!(c.base.as_str(), "http://example:7780/");
        let joined = join(&c.base, "redact");
        assert_eq!(joined.as_str(), "http://example:7780/redact");
    }

    #[tokio::test]
    async fn healthz_round_trip() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/healthz"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new(server.uri()).unwrap();
        client.healthz().await.unwrap();
    }

    #[tokio::test]
    async fn redact_round_trip_with_bearer() {
        let server = MockServer::start().await;
        let body = serde_json::json!({
            "redacted_text": "email [EMAIL_ADDRESS]",
            "findings": [{
                "entity_type": "EMAIL_ADDRESS",
                "start": 6,
                "end": 25,
                "score": 1.0
            }]
        });
        Mock::given(method("POST"))
            .and(path("/redact"))
            .and(header("authorization", "Bearer s3cret"))
            .and(body_json(
                serde_json::json!({"text": "email jane@example.com"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(&body))
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new(server.uri())
            .unwrap()
            .with_token(Some("s3cret"));
        let resp = client.redact("email jane@example.com").await.unwrap();
        assert_eq!(resp.redacted_text, "email [EMAIL_ADDRESS]");
        assert_eq!(resp.findings.len(), 1);
        assert_eq!(resp.findings[0].entity_type, "EMAIL_ADDRESS");
    }

    #[tokio::test]
    async fn surfaces_non_2xx_with_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/redact"))
            .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized"))
            .mount(&server)
            .await;

        let client = Client::new(server.uri()).unwrap();
        let err = client.redact("x").await.unwrap_err();
        match err {
            Error::Status { status, body } => {
                assert_eq!(status, 401);
                assert_eq!(body, "unauthorized");
            }
            other => panic!("expected Status, got {other:?}"),
        }
    }

    #[test]
    fn with_token_none_clears() {
        let c = Client::new("http://x").unwrap().with_token(Some("a"));
        assert_eq!(c.token.as_deref(), Some("a"));
        let c = c.with_token::<String>(None);
        assert!(c.token.is_none());
    }

    #[test]
    fn empty_token_treated_as_unset() {
        let c = Client::new("http://x").unwrap().with_token(Some(""));
        assert!(c.token.is_none());
    }
}

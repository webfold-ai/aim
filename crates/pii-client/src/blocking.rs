//! Blocking variant of [`crate::Client`] — enabled with the `blocking`
//! feature. Wraps [`reqwest::blocking`] so callers without a tokio runtime
//! (CLIs, build scripts, sync hot paths) can still talk to `pii-svc`.

use std::time::Duration;

use pii_core::{RedactRequest, RedactResponse};
use url::Url;

use crate::client_impl::Error;
use crate::{HEALTHZ_PATH, REDACT_PATH};

/// Blocking HTTP client for `pii-svc`.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::blocking::Client,
    base: Url,
    token: Option<String>,
}

impl Client {
    /// Build a blocking client against `base_url`.
    pub fn new(base_url: impl AsRef<str>) -> Result<Self, Error> {
        let base = parse_base(base_url.as_ref())?;
        Ok(Self {
            http: reqwest::blocking::Client::new(),
            base,
            token: None,
        })
    }

    /// Build with a pre-configured [`reqwest::blocking::Client`].
    pub fn with_http_client(
        base_url: impl AsRef<str>,
        http: reqwest::blocking::Client,
    ) -> Result<Self, Error> {
        let base = parse_base(base_url.as_ref())?;
        Ok(Self {
            http,
            base,
            token: None,
        })
    }

    /// Attach a bearer token (or clear with `None`).
    #[must_use]
    pub fn with_token<S: Into<String>>(mut self, token: Option<S>) -> Self {
        self.token = token.map(Into::into).filter(|t| !t.is_empty());
        self
    }

    /// Per-request timeout via a freshly-built [`reqwest::blocking::Client`].
    pub fn with_timeout(self, timeout: Duration) -> Result<Self, Error> {
        let http = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .build()?;
        Ok(Self { http, ..self })
    }

    /// `GET /healthz`.
    pub fn healthz(&self) -> Result<(), Error> {
        let url = join(&self.base, HEALTHZ_PATH);
        let resp = self.http.get(url).send()?;
        ensure_ok(resp).map(drop)
    }

    /// `POST /redact`.
    pub fn redact(&self, text: impl Into<String>) -> Result<RedactResponse, Error> {
        self.redact_request(&RedactRequest { text: text.into() })
    }

    /// `POST /redact` with a pre-built request body.
    pub fn redact_request(&self, req: &RedactRequest) -> Result<RedactResponse, Error> {
        let url = join(&self.base, REDACT_PATH);
        let mut http = self.http.post(url).json(req);
        if let Some(t) = &self.token {
            http = http.bearer_auth(t);
        }
        let resp = ensure_ok(http.send()?)?;
        Ok(resp.json::<RedactResponse>()?)
    }
}

fn parse_base(s: &str) -> Result<Url, Error> {
    let mut u = Url::parse(s).map_err(|source| Error::InvalidUrl {
        url: s.to_owned(),
        source,
    })?;
    if !u.path().ends_with('/') {
        let p = format!("{}/", u.path());
        u.set_path(&p);
    }
    Ok(u)
}

fn join(base: &Url, segment: &str) -> Url {
    base.join(segment).unwrap_or_else(|_| base.clone())
}

fn ensure_ok(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response, Error> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let body = resp.text().unwrap_or_default();
    Err(Error::Status { status, body })
}

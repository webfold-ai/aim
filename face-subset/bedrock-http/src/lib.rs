//! TEST STUB for `bedrock-http` — Rivet fork task `s3`.
//!
//! The real crate lives at the private git repo `https://github.com/Ptyktos/bedrock-http` and
//! cannot be fetched on this box (no credentials — see RESULT.md). This stub provides exactly
//! the surface `sangdb_core::s3` uses, with the same names and the same routing semantics
//! (`/`, `/:bucket`, `/:bucket/*key`), so the S3 face's HANDLERS can be mounted unmodified and
//! driven by a real HTTP client. It is NOT part of any product and asserts nothing about
//! sangdb; anything it gets wrong makes the face look worse, not better.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

// ── method / status ────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    GET,
    HEAD,
    POST,
    PUT,
    DELETE,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StatusCode(pub u16);

impl StatusCode {
    pub const OK: StatusCode = StatusCode(200);
    pub const NO_CONTENT: StatusCode = StatusCode(204);
    pub const BAD_REQUEST: StatusCode = StatusCode(400);
    pub const FORBIDDEN: StatusCode = StatusCode(403);
    pub const NOT_FOUND: StatusCode = StatusCode(404);
    pub const INTERNAL_SERVER_ERROR: StatusCode = StatusCode(500);
}

impl std::fmt::Display for StatusCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

// ── body ───────────────────────────────────────────────────────────────────────────────────────

pub trait IntoBody {
    fn into_body(self) -> Vec<u8>;
}

impl IntoBody for Vec<u8> {
    fn into_body(self) -> Vec<u8> {
        self
    }
}

impl IntoBody for &[u8] {
    fn into_body(self) -> Vec<u8> {
        self.to_vec()
    }
}

impl IntoBody for String {
    fn into_body(self) -> Vec<u8> {
        self.into_bytes()
    }
}

impl IntoBody for &str {
    fn into_body(self) -> Vec<u8> {
        self.as_bytes().to_vec()
    }
}

// ── headers ────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct HeaderValue(String);

impl HeaderValue {
    pub fn to_str(&self) -> std::result::Result<&str, ()> {
        Ok(&self.0)
    }
}

impl std::fmt::Display for HeaderValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Headers(Vec<(String, HeaderValue)>);

impl Headers {
    pub fn get(&self, name: &str) -> Option<&HeaderValue> {
        let key = name.to_ascii_lowercase();
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|(k, _)| k.clone()).collect()
    }
    fn insert(&mut self, name: &str, value: HeaderValue) {
        let key = name.to_ascii_lowercase();
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key, value)),
        }
    }
}

// ── request / response ────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default)]
pub struct PathParams(HashMap<String, String>);

impl PathParams {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

#[derive(Clone, Default)]
pub struct Extensions(HashMap<std::any::TypeId, Arc<dyn std::any::Any + Send + Sync>>);

impl Extensions {
    pub fn get<T: std::any::Any + Send + Sync + 'static>(&self) -> Option<&T> {
        self.0
            .get(&std::any::TypeId::of::<T>())
            .and_then(|a| (**a).downcast_ref::<T>())
    }
    fn insert<T: std::any::Any + Send + Sync + 'static>(&mut self, value: T) {
        self.0.insert(std::any::TypeId::of::<T>(), Arc::new(value));
    }
}

#[derive(Clone)]
pub struct Request {
    method: Method,
    path: String,
    query: String,
    headers: Headers,
    body: Vec<u8>,
    extensions: Extensions,
}

impl Request {
    pub fn method(&self) -> Method {
        self.method
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn headers(&self) -> &Headers {
        &self.headers
    }
    pub fn body(&self) -> &[u8] {
        &self.body
    }
    pub fn extensions(&self) -> &Extensions {
        &self.extensions
    }
}

#[derive(Clone)]
pub struct Response {
    status: StatusCode,
    headers: Headers,
    body: Vec<u8>,
}

impl Response {
    pub fn new(status: StatusCode, body: impl IntoBody) -> Self {
        Self { status, headers: Headers::default(), body: body.into_body() }
    }

    pub fn with_header(mut self, name: &str, value: impl std::fmt::Display) -> Self {
        self.headers.insert(name, HeaderValue(value.to_string()));
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

// ── routing ───────────────────────────────────────────────────────────────────────────────────

pub type BoxFuture = Pin<Box<dyn Future<Output = Response> + Send>>;
pub type BoxHandler = Arc<dyn Fn(Request) -> BoxFuture + Send + Sync>;

/// A handler is anything callable that maps a `Request` to a future `Response` -- both the plain
/// closures `s3.rs`'s `bind!` macro produces and an already-boxed `BoxHandler` (which the
/// `router_with_auth` layer returns) satisfy it.
pub trait IntoHandler {
    fn into_handler(self) -> BoxHandler;
}

impl<F, Fut> IntoHandler for F
where
    F: Fn(Request) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    fn into_handler(self) -> BoxHandler {
        Arc::new(move |req| Box::pin(self(req)))
    }
}

#[derive(Clone)]
struct Route {
    method: Method,
    pattern: String,
    handler: BoxHandler,
}

#[derive(Clone, Default)]
pub struct Router {
    routes: Arc<Vec<Route>>,
    layers: Arc<Vec<Arc<dyn Fn(BoxHandler) -> BoxHandler + Send + Sync>>>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    fn push<H: IntoHandler>(mut self, method: Method, pattern: &str, handler: H) -> Self {
        Arc::make_mut(&mut self.routes).push(Route {
            method,
            pattern: pattern.to_string(),
            handler: handler.into_handler(),
        });
        self
    }

    pub fn route<H: IntoHandler>(self, method: Method, pattern: &str, handler: H) -> Self {
        self.push(method, pattern, handler)
    }

    pub fn get<H: IntoHandler>(self, pattern: &str, handler: H) -> Self {
        self.push(Method::GET, pattern, handler)
    }

    pub fn layer(
        mut self,
        layer: impl Fn(BoxHandler) -> BoxHandler + Send + Sync + 'static,
    ) -> Self {
        Arc::make_mut(&mut self.layers).push(Arc::new(layer));
        self
    }

    fn handler(&self, req: &Request) -> Option<(BoxHandler, Request)> {
        for route in self.routes.iter() {
            if route.method != req.method {
                continue;
            }
            if let Some(params) = match_pattern(&route.pattern, &req.path) {
                let mut req = req.clone();
                req.extensions = Extensions::default();
                req.extensions.insert(PathParams(params));
                let mut h = route.handler.clone();
                for layer in self.layers.iter() {
                    h = layer(h);
                }
                return Some((h, req));
            }
        }
        None
    }
}

/// `/` -> None params; `/:bucket` -> {"bucket": "b"}; `/:bucket/*key` -> {"bucket","key"} with
/// `key` holding the REST of the path, verbatim (S3 keys are full paths).
fn match_pattern(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let pat: Vec<&str> = pattern.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut params = HashMap::new();
    let mut i = 0;
    while i < pat.len() {
        let p = pat[i];
        if let Some(name) = p.strip_prefix('*') {
            let rest = seg.get(i..).unwrap_or(&[]).join("/");
            params.insert(name.to_string(), rest);
            return Some(params);
        }
        let s = *seg.get(i)?;
        if let Some(name) = p.strip_prefix(':') {
            params.insert(name.to_string(), s.to_string());
        } else if p != s {
            return None;
        }
        i += 1;
    }
    if seg.len() != pat.len() {
        return None;
    }
    Some(params)
}

// ── server ───────────────────────────────────────────────────────────────────────────────────

pub async fn serve(addr: &str, router: Router) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    loop {
        let (stream, _) = listener.accept().await?;
        let router = router.clone();
        tokio::spawn(async move {
            let _ = connection(stream, router).await;
        });
    }
}

async fn connection(
    stream: tokio::net::TcpStream,
    router: Router,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = stream;
    let mut buf: Vec<u8> = Vec::with_capacity(8192);
    let mut chunk = [0u8; 8192];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        // Read headers.
        let head_end = match buf.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(p) => p + 4,
            None => continue,
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut lines = head.split("\r\n");
        let request_line = lines.next().unwrap_or_default().to_string();
        let mut headers = Headers::default();
        let mut content_length = 0usize;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
                headers.insert(k.trim(), HeaderValue(v.trim().to_string()));
            }
        }
        while buf.len() < head_end + content_length {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body: Vec<u8> = buf[head_end..head_end + content_length].to_vec();

        let mut parts = request_line.split_whitespace();
        let method = match parts.next().unwrap_or_default() {
            "GET" => Method::GET,
            "HEAD" => Method::HEAD,
            "POST" => Method::POST,
            "PUT" => Method::PUT,
            "DELETE" => Method::DELETE,
            _ => Method::GET,
        };
        let target = parts.next().unwrap_or("/");
        let close = headers
            .get("connection")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("close"))
            .unwrap_or(false);
        let (path, query) = match target.split_once('?') {
            Some((p, q)) => (p.to_string(), q.to_string()),
            None => (target.to_string(), String::new()),
        };
        let req = Request { method, path, query, headers, body, extensions: Extensions::default() };

        let response = match router.handler(&req) {
            Some((h, r)) => h(r).await,
            None => Response::new(StatusCode::NOT_FOUND, "no route"),
        };

        let mut out = format!(
            "HTTP/1.1 {} {}\r\ncontent-length: {}\r\n",
            response.status.0,
            reason(response.status.0),
            response.body.len()
        );
        for name in response_header_names(&response) {
            out.push_str(&format!(
                "{}: {}\r\n",
                name,
                response.headers.get(&name).map(|v| v.to_string()).unwrap_or_default()
            ));
        }
        out.push_str("\r\n");
        let body_preview: String = String::from_utf8_lossy(&response.body[..response.body.len().min(200)])
            .replace('\n', " ");
        eprintln!(
            "[stub] {} {} -> {} ct={} body_len={} body={:?}",
            request_line.split_whitespace().next().unwrap_or("?"),
            target,
            response.status.0,
            response.headers.get("content-type").map(|v| v.to_string()).unwrap_or_default(),
            response.body.len(),
            body_preview
        );
        let mut raw = out.into_bytes();
        raw.extend_from_slice(&response.body);
        stream.write_all(&raw).await?;
        stream.flush().await?;
        if close {
            return Ok(());
        }
        buf.clear();
    }
}

fn response_header_names(r: &Response) -> Vec<String> {
    r.headers.names()
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    }
}
// ── test client ───────────────────────────────────────────────────────────────────────────────
//
// `s3.rs`'s own `#[cfg(test)] mod tests` drives the face over a real socket through
// `bedrock_http::Client`. The stub server alone cannot run those proofs, so the client is stubbed
// too -- just enough of it (`new`, `get`, `put`, `.body`, `.send`, `.status`, `.text`) for the
// two tests verbatim. Same caveat as the server: this is a test harness, not the real crate's
// client, and nothing here is claimed about it.

#[derive(Clone)]
pub struct Client {
    base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self { base: String::new() }
    }

    pub fn get(&self, url: impl Into<String>) -> RequestBuilder {
        self.request(Method::GET, url.into())
    }

    pub fn put(&self, url: impl Into<String>) -> RequestBuilder {
        self.request(Method::PUT, url.into())
    }

    fn request(&self, method: Method, url: String) -> RequestBuilder {
        let rest = url.strip_prefix("http://").unwrap_or(&url).to_string();
        let (authority, path) = match rest.split_once('/') {
            Some((a, p)) => (a.to_string(), format!("/{p}")),
            None => (rest.clone(), "/".to_string()),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().unwrap_or(80)),
            None => (authority, 80),
        };
        RequestBuilder { host, port, method, path, body: Vec::new(), base: self.base.clone() }
    }
}

pub struct RequestBuilder {
    host: String,
    port: u16,
    method: Method,
    path: String,
    body: Vec<u8>,
    base: String,
}

impl RequestBuilder {
    pub fn body(mut self, body: impl IntoBody) -> Self {
        self.body = body.into_body();
        self
    }

    pub async fn send(self) -> Result<TestResponse> {
        let verb = match self.method {
            Method::GET => "GET",
            Method::HEAD => "HEAD",
            Method::POST => "POST",
            Method::PUT => "PUT",
            Method::DELETE => "DELETE",
        };
        let req = format!(
            "{verb} {path} HTTP/1.1\r\nhost: {host}:{port}\r\ncontent-length: {len}\r\nconnection: close\r\n\r\n",
            path = self.path,
            host = self.host,
            port = self.port,
            len = self.body.len()
        );
        let mut stream = tokio::net::TcpStream::connect((self.host.as_str(), self.port)).await?;
        let mut raw = req.into_bytes();
        raw.extend_from_slice(&self.body);
        stream.write_all(&raw).await?;
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await?;
        let split = resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|p| (p + 4, resp.len()))
            .unwrap_or((0, 0));
        let head = String::from_utf8_lossy(&resp[..split.0]).to_string();
        let body = resp[split.0..split.1].to_vec();
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let _ = &self.base;
        Ok(TestResponse { status, body })
    }
}

pub struct TestResponse {
    status: u16,
    body: Vec<u8>,
}

impl TestResponse {
    pub fn status(&self) -> StatusCode {
        StatusCode(self.status)
    }

    pub async fn text(self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.body).to_string())
    }

    pub async fn bytes(self) -> Result<Vec<u8>> {
        Ok(self.body)
    }
}

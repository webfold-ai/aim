//! `pii-worker` — the Cloudflare Worker edge deployment of `pii-svc`.
//!
//! One Rust engine ([`pii_core`], the regex+checksum / secrets / intl / identity /
//! resonance tier — no ONNX, so it runs in the Workers wasm sandbox), two jobs:
//!
//!  * **Serve the static Dioxus web app** (the `[assets]` binding in
//!    `wrangler.toml`) — the install-free, public GUI. Redaction *in that app*
//!    happens entirely in the browser (the same `pii-core` compiled to wasm);
//!    text never leaves the device. The Worker is just the CDN for it.
//!  * **`POST /redact`** `{ "text": "..." }` → `{ "redacted_text", "findings" }`
//!    — the pademelon PII-backend contract, for programmatic clients that want a
//!    hosted endpoint instead of self-hosting `pii-svc`. The GUI does **not**
//!    call this (it redacts locally); it exists for `curl`, pademelon, CI, etc.
//!
//! `GET /healthz` → `"ok"`. CORS is wide open (`*`, no credentials) and there is
//! **no auth** — the endpoint is stateless and stores/logs nothing, so the only
//! thing an attacker can do is redact their own text. Front it with Cloudflare
//! rate-limiting if you expose it publicly.

use pii_core::{Engine, PassConfig, RedactRequest};
use worker::{event, Context, Env, Method, Request, Response, Result};

/// Build the deterministic, model-free engine. Cheap to construct per request
/// (no ONNX session, no model download) — `ner: false` because there is no
/// GLiNER model in the wasm sandbox; the pure-Rust passes carry the edge tier.
fn engine() -> Engine {
    Engine::new(
        PassConfig {
            regex: true,      // regex+checksum + secrets + intl national IDs
            ner: false,       // no ONNX model at the edge
            identity: false,  // no operator denylist server-side
            resonance: false, // precision-first default (resonance is opt-in / over-emits)
        },
        None,
        None,
    )
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    console_error_panic_hook::set_once();

    let method = req.method();
    let path = req.path();

    match (method, path.as_str()) {
        (Method::Get, "/healthz") => Response::ok("ok"),
        // CORS preflight for the public /redact endpoint.
        (Method::Options, "/redact") => with_cors(Response::empty()?),
        (Method::Post, "/redact") => with_cors(redact(req).await?),
        // Everything else is the static web app. `not_found_handling` in
        // wrangler.toml turns client-side routes into the SPA's index.html.
        _ => match env.assets("ASSETS") {
            Ok(assets) => assets.fetch_request(req).await,
            Err(e) => Response::error(format!("assets binding unavailable: {e}"), 500),
        },
    }
}

/// Parse `{ "text": "..." }`, run the engine, return `{ redacted_text, findings }`.
/// A bad/absent body is a `400`; nothing here can panic or block.
async fn redact(mut req: Request) -> Result<Response> {
    let Ok(body) = req.json::<RedactRequest>().await else {
        return Response::error("expected JSON body { \"text\": \"...\" }", 400);
    };
    let resp = engine().redact(&body.text);
    Response::from_json(&resp)
}

/// Open CORS so the hosted `/redact` can be called from any origin (it is a
/// stateless, no-auth, no-cookie endpoint — there is nothing to protect with
/// same-origin policy).
fn with_cors(mut resp: Response) -> Result<Response> {
    let headers = resp.headers_mut();
    headers.set("Access-Control-Allow-Origin", "*")?;
    headers.set("Access-Control-Allow-Methods", "POST, OPTIONS")?;
    headers.set("Access-Control-Allow-Headers", "content-type")?;
    headers.set("Access-Control-Max-Age", "86400")?;
    Ok(resp)
}

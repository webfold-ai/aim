//! `aim-webui` — operator console for AIM.
//!
//! Mounted under `/admin/*` and `/admin` (root). Server-rendered with
//! `maud`; static assets are embedded via `rust-embed`. Authentication
//! follows AIM's existing mesh-local pattern: every request must carry
//! `X-Caller-Realm: Operator` (matched by the deployment fronting AIM
//! — Cloudflare/NetBird tunnel + mTLS). This crate does not own user
//! authentication; in production the proxy injects the headers based
//! on the operator's session with whichever workforce IdP fronts the
//! console.
//!
//! ## Views
//!
//! | Path | Purpose |
//! |---|---|
//! | `/admin`              | dashboard (key store, trusted issuers, audience map, may_act backend) |
//! | `/admin/inspect`      | act-chain inspector (paste a JWT, see chain visualised) |
//! | `/admin/playground`   | mint + exchange + verify forms |
//! | `/admin/keys`         | key store view + key-rotation action |
//! | `/admin/config`       | trusted-issuer / audience-realm config (read-only; env-driven) |
//! | `/admin/_static/*`    | embedded CSS + JS |
//!
//! All HTML responses go through `views::page()` which wraps the
//! rendered fragment in the common chrome (nav, title, embedded CSS).
//!
//! ## State
//!
//! The crate operates against the existing [`aim_server`-style]
//! `Arc<dyn KeyStore>` / `Arc<Broker>` / config strings — wired in
//! via [`WebUiState`]. The HTML routes don't issue tokens themselves;
//! the playground POSTs to the underlying JSON routes and renders the
//! response in-place.

#![cfg_attr(not(test), deny(unsafe_code))]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::items_after_statements))]
// Internal-only crate: handlers + view data types are referenced across
// modules but never re-exported from this crate's public surface.
// `unreachable_pub` would flag every one; `pub(crate)` everywhere would
// make the modules harder to read.
#![allow(unreachable_pub)]
// axum extractors (`State<...>`, `Form<...>`, `HeaderMap`) are
// consumed by value into handler functions even when we only borrow them.
#![allow(clippy::needless_pass_by_value)]
// Module-level docs use unbacktick'd identifiers in prose.
#![allow(clippy::doc_markdown)]
// Some handlers are async to satisfy axum's signature requirements.
#![allow(clippy::unused_async)]

mod assets;
mod handlers;
mod views;

pub use handlers::WebUiState;

use axum::routing::{get, post};
use axum::Router;

/// Build the operator-console router.
///
/// The returned router expects [`WebUiState`] to be attached via
/// `.with_state(...)` by the caller — `aim-server`'s binary owns
/// the actual key store + broker.
pub fn build_webui_router() -> Router<WebUiState> {
    Router::new()
        .route("/admin", get(handlers::dashboard))
        .route("/admin/inspect", get(handlers::inspect_form))
        .route("/admin/inspect", post(handlers::inspect_submit))
        .route("/admin/playground", get(handlers::playground))
        .route("/admin/playground/mint", post(handlers::playground_mint))
        .route("/admin/playground/exchange", post(handlers::playground_exchange))
        .route("/admin/playground/verify", post(handlers::playground_verify))
        .route("/admin/keys", get(handlers::keys_view))
        .route("/admin/keys/rotate", post(handlers::keys_rotate))
        .route("/admin/config", get(handlers::config_view))
        .route("/admin/_static/{*path}", get(handlers::static_asset))
}

//! Static assets embedded into the binary via `rust-embed`.
//!
//! Files under `assets/` at compile time become `Assets::get("name")`
//! at runtime. We keep the bundle deliberately small: one CSS file,
//! one JS file (vanilla fetch + a tiny "swap response into target"
//! helper — chosen over htmx for v0.1 because the build sandbox
//! couldn't fetch htmx to vendor it. A future PR can drop a vendored
//! `htmx.min.js` here and switch the inline `data-fetch` attributes to
//! `hx-*` without changing any handler.)

use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/assets"]
pub struct Assets;

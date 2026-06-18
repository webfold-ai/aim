# pii-worker — Cloudflare Worker (static app + `/redact` API)

A [workers-rs](https://github.com/cloudflare/workers-rs) Worker that does two
things with one Rust engine ([`pii-core`](../crates/pii-core), the regex+checksum
/ secrets / intl / identity / resonance tier — no ONNX, so it runs in the Workers
wasm sandbox):

1. **Serves the static [Dioxus app](../app)** at a public URL. Redaction *in that
   app* still happens entirely in the browser — the Worker is just its CDN, so
   the hosted page is as private as the local build (no text egress).
2. **`POST /redact`** — the pademelon PII-backend contract, for programmatic
   clients that want a hosted endpoint instead of self-hosting `pii-svc`.

```text
GET  /healthz                    -> 200 "ok"
POST /redact  { "text": "..." }  -> 200 { "redacted_text": "...",
                                          "findings": [ { entity_type, start, end, score }, ... ] }
*                                -> the static web app (SPA fallback to index.html)
```

`/redact` is **stateless, no-auth, open-CORS** and logs/stores nothing — the only
thing a caller can do is redact their own text. Put Cloudflare rate-limiting in
front if you expose it widely.

```bash
curl -s https://<your-worker>/redact -H 'content-type: application/json' \
     -d '{"text":"email jane.doe@example.com, TFN 123456782"}'
```

## Deploy

Prerequisites: a Cloudflare account, `npx wrangler` (Wrangler 4+), Rust + the wasm
target (`rustup target add wasm32-unknown-unknown`), and
`cargo install worker-build@0.8`.

```bash
./build-assets.sh        # builds the Dioxus web app -> ./public  (needs `dx`)
npx wrangler deploy      # builds the worker wasm (via ./build.sh) + uploads ./public
```

`wrangler dev` runs it locally. `wrangler deploy --dry-run` validates the bundle
without publishing.

## Files

```
worker/
  Cargo.toml         standalone workspace; worker + pii-core (no-default-features)
  src/lib.rs         the fetch handler: /healthz, /redact, else -> ASSETS
  wrangler.toml      build command + [assets] (static app, SPA fallback)
  build.sh           wraps `worker-build` (see note below)
  build-assets.sh    builds the web app and stages it into ./public
  .cargo/config.toml enables the wasm reference-types feature
```

## Note: `build.sh`

`wrangler`'s build command is `./build.sh`, not `worker-build` directly. That's a
workaround for a worker-build 0.8.5 / wasm-bindgen 0.2.125 incompatibility: the
abort-handler "catch wrappers" need an externref table that only gets created
when `wasm-bindgen --reference-types` runs, but worker-build doesn't pass that
flag. `build.sh` wraps worker-build's cached `wasm-bindgen` so the flag is always
added. It's idempotent and version/arch-agnostic; delete it once worker-build
passes `--reference-types` itself. See the comments in `build.sh` for detail.

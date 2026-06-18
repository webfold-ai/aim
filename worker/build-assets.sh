#!/usr/bin/env bash
# Build the Dioxus web app and stage it into ./public so `wrangler deploy` can
# upload it as the Worker's static assets. Run this before deploying.
#
#   ./build-assets.sh        # release web build -> worker/public
#
# Requires the Dioxus CLI (`dx`). On a normal machine `dx` downloads the few
# tools it needs (wasm-bindgen, wasm-opt, esbuild) on first run. In a locked-down
# network, put those three on PATH and export NO_DOWNLOADS=1 so `dx` uses them.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"

( cd "$ROOT/app" && dx build --web --release )

DIST="$ROOT/app/target/dx/pii-redactor/release/web/public"
[ -d "$DIST" ] || { echo "build output not found: $DIST" >&2; exit 1; }

rm -rf "$HERE/public"
mkdir -p "$HERE/public"
cp -a "$DIST/." "$HERE/public/"
echo "staged web app -> $HERE/public"

#!/usr/bin/env bash
# Build the worker wasm + JS shim for wrangler.
#
# Why this wrapper exists: worker-build 0.8.5 invokes wasm-bindgen with
# `--force-enable-abort-handler` (to turn Rust panics into JS errors) but does
# NOT pass `--reference-types`. With wasm-bindgen 0.2.125 the abort-handler
# "catch wrappers" need an externref table, which only gets created when the
# `--reference-types` transform runs — so the build dies with
# "externref table required for catch wrappers".
#
# worker-build calls its own cached wasm-bindgen by absolute path (it ignores
# $PATH), so we can't shim it via PATH. Instead we wrap that cached binary
# in-place so every call gets `--reference-types`. The wrapper is idempotent and
# version/arch-agnostic (it globs the cache), so this is safe to re-run and works
# in CI. Remove it the day worker-build passes the flag itself.
set -euo pipefail
cd "$(dirname "$0")"

# Build the wasm with reference-types on (belt-and-suspenders; also set in
# .cargo/config.toml). The decisive fix is the wasm-bindgen flag below.
export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+reference-types"

wrap_wasm_bindgen() {
  local found=1 bg
  for bg in "$HOME"/.cache/worker-build/wasm-bindgen-*/wasm-bindgen; do
    [ -f "$bg" ] || continue
    found=0
    grep -q REFTYPES_WRAPPER "$bg" 2>/dev/null && continue   # already wrapped
    mv "$bg" "$bg.real"
    cat > "$bg" <<WRAP
#!/usr/bin/env bash
# REFTYPES_WRAPPER — injected by worker/build.sh (see comment there).
# Pass --version/--help straight through so worker-build's version check works.
for a in "\$@"; do case "\$a" in --version|-V|--help|-h) exec "$bg.real" "\$@";; esac; done
exec "$bg.real" "\$@" --reference-types
WRAP
    chmod +x "$bg"
  done
  return $found
}

if ! wrap_wasm_bindgen; then
  # Cache is empty (clean machine / CI). Run once to make worker-build download
  # its wasm-bindgen — this attempt fails at the bindgen step, which is expected;
  # then we wrap the freshly-cached binary and run for real.
  echo "worker/build.sh: priming worker-build's wasm-bindgen cache…" >&2
  worker-build --release "$@" >/dev/null 2>&1 || true
  wrap_wasm_bindgen || { echo "worker/build.sh: could not find worker-build's wasm-bindgen to patch" >&2; exit 1; }
fi

exec worker-build --release "$@"

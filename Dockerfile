# syntax=docker/dockerfile:1
#
# AIM server — multi-stage build.
#
#   docker build -t sanguinehost/aim:dev .
#   docker run --rm -e AIM_KEY_STORE_PATH=/keys -v ./dev-keys:/keys:ro \
#     -e AIM_LISTEN=0.0.0.0:8443 -p 8443:8443 sanguinehost/aim:dev
#
# For a full local stack (AIM + Postgres) use `docker compose up` /
# `make dev` instead — see docker-compose.yml.

# ── builder ─────────────────────────────────────────────────────────
FROM rust:1.82-slim-bookworm AS builder

# OpenSSL/pkg-config aren't needed (we use rustls everywhere); the
# slim image already has a C toolchain for the few crates that need it.
WORKDIR /build

# Copy the workspace. `upstream/zeroid` is excluded from the Cargo
# workspace and is .dockerignore'd, so it's not in the context.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# Build the server binary with Postgres idempotency + the operator
# console. Both webui assets and the SQL migrations are baked into the
# binary, so the final image needs nothing beyond the CA bundle.
# (Add a cargo-chef dependency-cache layer here if build times become
# a problem; for v0.1.0 a plain build is fine.)
RUN cargo build --release --locked -p aim-server --features "postgres,webui"

# ── runtime ─────────────────────────────────────────────────────────
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin aim

COPY --from=builder /build/target/release/aim-server /usr/local/bin/aim-server

USER aim
EXPOSE 8443

# Config is entirely env-driven — see crates/aim-server/src/main.rs:
#   AIM_KEY_STORE_PATH (required), AIM_ISSUER_URL, AIM_LISTEN,
#   AIM_TRUSTED_ISSUERS, AIM_AUDIENCE_REALMS, AIM_DATABASE_URL,
#   AIM_OAUTH_RATE_PER_MIN, RUST_LOG.
ENTRYPOINT ["/usr/local/bin/aim-server"]

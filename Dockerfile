# pii-svc — multi-stage build. Builder: rust:1.82 (matches workspace rust-version). Runtime:
# debian:bookworm-slim + just the certs/libs the binary and the ONNX runtime need.
#
# The `ort` crate (pulled in transitively by gline-rs when the `ner` feature is on) needs an
# ONNX Runtime shared library at run time. By default `ort` downloads a prebuilt one at build
# time and links it; if you're behind a proxy or want to vendor it, set ORT_LIB_LOCATION /
# ORT_DYLIB_PATH and adjust accordingly. For a no-ONNX image, build with
# `--build-arg FEATURES=--no-default-features` (regex/checksum only).

ARG RUST_VERSION=1.82
FROM rust:${RUST_VERSION}-bookworm AS builder
ARG FEATURES=""
WORKDIR /src
COPY Cargo.toml ./
COPY crates ./crates
# (No dependency-cache pre-build layer or committed Cargo.lock here — keep it small; add a
# cargo-chef/locked layer if build time bites.)
RUN cargo build --release --bin pii-svc ${FEATURES}

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libgomp1 curl \
    && rm -rf /var/lib/apt/lists/*
# Non-root, with a writable model-cache dir (compose mounts a volume there).
RUN useradd --system --uid 10001 --create-home --home-dir /home/pii pii \
    && mkdir -p /var/cache/pii-model && chown pii:pii /var/cache/pii-model
COPY --from=builder /src/target/release/pii-svc /usr/local/bin/pii-svc
USER pii
ENV HF_HOME=/var/cache/pii-model \
    PII_SVC_PORT=7780
EXPOSE 7780
ENTRYPOINT ["/usr/local/bin/pii-svc"]

.PHONY: help dev-keys dev down test test-pg clippy fmt check

help:
	@echo "AIM — make targets:"
	@echo "  dev-keys   generate dev-keys/dev.active.pem (ES256, PKCS#8) if absent"
	@echo "  dev        dev-keys + docker compose up --build  (AIM + Postgres)"
	@echo "  down       docker compose down -v  (also drops the pg volume)"
	@echo "  test       cargo test --workspace"
	@echo "  test-pg    cargo test -p aim-broker --features postgres -- --ignored  (needs DATABASE_URL)"
	@echo "  clippy     cargo clippy --workspace --all-targets -- -D warnings"
	@echo "  fmt        cargo fmt --all"
	@echo "  check      cargo check --workspace"

dev-keys:
	@mkdir -p dev-keys
	@if [ ! -f dev-keys/dev.active.pem ]; then \
	  openssl ecparam -name prime256v1 -genkey -noout \
	    | openssl pkcs8 -topk8 -nocrypt -out dev-keys/dev.active.pem \
	    && echo "wrote dev-keys/dev.active.pem"; \
	else echo "dev-keys/dev.active.pem already exists"; fi

dev: dev-keys
	docker compose up --build

down:
	docker compose down -v

test:
	cargo test --workspace

test-pg:
	cargo test -p aim-broker --features postgres -- --ignored

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

fmt:
	cargo fmt --all

check:
	cargo check --workspace

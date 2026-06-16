# Changelog

All notable changes to AIM are recorded here. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); versions follow
[SemVer](https://semver.org/).

## [Unreleased] — v0.1.0 (preparing)

First functional release. AIM is the Non-Human Identity (NHI)
provider + RFC 8693 token-exchange broker for the Sanguinehost /
Tasmanian Cloud stack: it mints agent identities (SPIFFE URI
subjects, ES256 signatures) and exchanges customer-realm,
operator-realm, and agent-realm subject tokens — issued by any
trusted peer OIDC IdP or AIM itself — into composite tokens carrying
a nested `act` delegation chain.

### Added

- **`aim-core`** — ES256 JWT signing, RFC 7517 JWKS, RFC 7638 `kid`
  derivation, `FileKeyStore` (PEM keys, `*.active.pem` convention +
  rotation-window keys), strongly-typed `Claims` with a 300-second TTL
  cap, `ActChain` (RFC 8693 §4.1.5 nested encoding), `InMemoryIdempotency`.
- **`aim-issuer`** — initial agent-token issuance: `AgentIssuer` trait
  + `DefaultIssuer` (request policy: `spiffe://` `sub`, non-empty
  `aud`, TTL cap), `Attestor` trait + `StubAttestor` (accepts
  `Realm::Operator` callers; hardware/WebAuthn attestation is a later
  iter). Emits a structured `aim.agent.issued` audit event.
- **`aim-broker`** — RFC 8693 token-exchange grant (`exchange()`):
  idempotency cache, `requested_token_type` check, mandatory non-empty
  `audience`, subject-token verification (`TokenVerifier` /
  `InMemoryVerifier`, realm derived from the `iss` URL — never
  self-asserted), delegation-depth cap (default 3), default-deny
  cross-realm exchange, actor-token requirement for agent-realm
  audiences with `jti`-replay defence, `may_act` enforcement
  (`MayActChecker` trait), scope attenuation (subset of subject scope),
  composite-token mint (top-level subject preserved per §4.1.6, nested
  `act`), response caching, `aim.token.exchanged` audit event.
  `PostgresIdempotency` behind the `postgres` feature (shared cache for
  multi-replica deployments; `sweep_expired` for cleanup).
- **`aim-server`** — axum HTTP surface:
  - `GET /healthz` — liveness
  - `GET /readyz` — readiness (key-store check; DB stub)
  - `GET /.well-known/openid-configuration` — RFC 8414 discovery
  - `GET /.well-known/jwks.json` — RFC 7517 keyset
  - `POST /agents/{id}/tokens` — mint an agent token (mesh-only)
  - `POST /oauth/token` — RFC 8693 token-exchange grant
  - Per-source-IP rate limiting on `/oauth/token` (429 + `Retry-After`).
  - RFC 6749 / RFC 8693-shaped error responses.
  - Env config: `AIM_KEY_STORE_PATH`, `AIM_ISSUER_URL`, `AIM_LISTEN`,
    `AIM_TRUSTED_ISSUERS` (additional issuers + realms), `AIM_AUDIENCE_REALMS`
    (cross-realm gate), `AIM_DATABASE_URL` (Postgres idempotency, with
    the `postgres` feature), `AIM_OAUTH_RATE_PER_MIN`.
- **`docs/`** — ARCHITECTURE, ROADMAP, UPSTREAM-IMPORT, MIGRATION-INVENTORY.
- **`migrations/0001_idempotency.sql`** — explicit-migration path for
  the Postgres idempotency table (the `postgres` build also bootstraps
  it in-process).
- **`SpiceDbMayActChecker`** (behind the `spicedb` feature) — `may_act`
  enforcement backed by SpiceDB: `CheckPermission(twn/agent:<actor>,
  "may_act_as", twn/<realm>:<subject>)` over the deployed `twn-aim`
  schema, via a git dep on
  [`sanguinehost/authzed-rs`](https://github.com/sanguinehost/authzed-rs).
  SpiceDB FALSE → `invalid_grant`; SpiceDB unreachable / schema
  mismatch → `temporarily_unavailable` (fail loud, not fail open).
  `aim-server` wires it when built `--features spicedb` *and*
  `AIM_SPICEDB_ENDPOINT` + `AIM_SPICEDB_PSK` are set; otherwise the
  no-op `AllowAllMayActChecker`. A failed SpiceDB connect at startup
  is fatal.
- 115 tests; `cargo clippy --workspace --all-targets` clean (default,
  `--features postgres`, and `--features spicedb`).
- **`aim-client`** — typed Rust SDK over the HTTP surface. Wraps every
  route (`mint`, `exchange`, `verify`, `discovery`, `jwks`,
  `healthz`/`readyz`) with fluent builders + a `ClientError` enum that
  surfaces RFC 6749-style error payloads, 429 + `Retry-After`, and
  builder-validation failures. 14 wiremock-driven tests.
- **`aim-webui`** — operator console under `/admin/*`, enabled by
  building `aim-server --features webui`. Server-rendered with `maud`,
  assets embedded via `rust-embed`. Dashboard (key store, trusted
  issuers, audience map, `may_act` backend); JWT inspector
  (header/claims/flattened `act` chain); token playground (mint +
  exchange + verify forms); keys view + on-disk rotation
  (`AIM_WEBUI_KEY_ROTATION=1`); read-only config view of the env
  bindings. Gated on `X-Caller-Realm: Operator`.
- **Supply chain hardening** — Semgrep (`p/default + p/rust +
  p/dockerfile + p/github-actions + p/secrets`), CodeQL (rust +
  actions), cargo-deny (advisories + licenses + bans + sources),
  OpenSSF Scorecard (weekly), Dependabot (cargo + github-actions +
  docker, weekly). All workflow actions pinned to commit SHAs;
  workflow-level `permissions: contents: read`.
- **Release pipeline** — `.github/workflows/release.yml` builds
  `linux/amd64` + `linux/arm64`, pushes to `ghcr.io/sanguinehost/aim`,
  signs with cosign (keyless OIDC), attaches build-time SLSA
  provenance + SBOM (via `docker/build-push-action` referrers), and
  uploads a separate CycloneDX SBOM artifact to the GitHub Release.
  Includes an inline signature-verification smoke check.
- `SECURITY.md` with private vulnerability disclosure contact.

### Removed

- **`upstream/zeroid/` Go subtree.** Deleted now that the Rust port
  is feature-complete (Phases 1–5). The 102-file Go reference was
  excluded from the Cargo workspace and `.dockerignore`'d throughout
  its life — the removal frees ~2 MB of source tree and one
  ongoing-maintenance touchpoint (the upstream-sync workflow).
  Attribution per Apache-2.0 §4 is preserved in `NOTICE.md`; the
  upstream source remains reachable at the URL there. The removal
  commit's parent retains the last-vendored snapshot
  (`highflame-ai/zeroid@8843988`).

### Known limitations

- **The default build's `may_act` enforcement is a no-op.** Out of the
  box AIM wires `AllowAllMayActChecker`. To actually enforce `may_act`,
  build `--features spicedb` and set `AIM_SPICEDB_ENDPOINT` +
  `AIM_SPICEDB_PSK` (and deploy a SpiceDB with the `twn-aim` schema —
  the schema must define `permission may_act_as` on `twn/agent`). If
  you deploy the default build, the controls that *are* enforced are:
  the cross-realm gate, the delegation-depth cap, the 5-minute token
  TTL, and the actor-token `jti` replay window. **`authzed-rs` is a
  private repo — the `spicedb` build fetches it over SSH**
  (`CARGO_NET_GIT_FETCH_WITH_CLI=true` if your libgit2 doesn't pick up
  the SSH agent).
- **`jsonwebtoken::EncodingKey` does not zeroize.** The zeroizing
  `p256::SigningKey` is retained on `LoadedKey` for a future hardened
  signer path that signs JWS directly; until then private-key bytes
  may persist in `EncodingKey`'s heap allocation.
- **Single-region.** No multi-region story. Operators needing
  geo-redundancy should run multiple AIM deployments behind their own
  routing.
- **Header-derived authority is mesh-only.** `POST /agents/{id}/tokens`
  trusts `X-Caller-Realm` / `X-Caller-Id`, and the `/oauth/token` rate
  limiter trusts `X-Forwarded-For`. These carry no authority off the
  management mesh / behind the proxy — never expose these routes
  publicly without the proxy in front. Phase 5b replaces the
  `X-Caller-*` headers with bearer-JWT verification via
  `agent-identity-resolver`.
- **Idempotency `actor-jti` sentinels share the idempotency table.**
  Replay-defence rows (`actor-jti:<jti>`, status 0, 5-min TTL) live in
  the same table as response cache entries. Functionally fine; a future
  iter may split them.
- **Multi-audience `/oauth/token` requests** arrive as a single
  comma-separated `audience` field, not RFC 8693 repeated parameters
  (audience values are URLs; commas would be `%2C`-encoded). Proper
  repeated-parameter parsing is a Phase 5b refinement.

### Dependencies

- Hard fork of [`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid)
  (Go); AIM is a Rust reimplementation, not a wrapper. The upstream
  source was vendored as a `git subtree` during the porting work
  (2026-05-09 → 2026-06-16) and removed once the port reached feature
  parity. Attribution in `NOTICE.md`.
- Apache-2.0 (matches upstream).

[Unreleased]: https://github.com/sanguinehost/aim/commits/main

# AIM Roadmap

Sequence of milestones to v0.1.0. Each phase has explicit acceptance
criteria so a contributor can pick up cold and run the phase
end-to-end.

Complexity: S (≤ 1 day), M (1–3 days), L (3–7 days).

---

## Status

| Phase | State | Notes |
|---|---|---|
| 1 — `aim-core` primitives | ✅ done | `Claims`/`Realm`/`DelegationStep`/`ActChain`, `KeyStore`/`FileKeyStore`, RFC-7517 `Jwks`, RFC-7638 `kid`, `JwtSigner` (ES256), `InMemoryIdempotency`. 45 tests. |
| 2 — `aim-issuer` + `/agents/{id}/tokens` | ✅ done | `Attestor` + `StubAttestor`, `DefaultIssuer`, `aim-server` route, OIDC discovery, `/healthz`, JWKS. |
| 3 — `aim-broker` + `/oauth/token` | ✅ done | RFC 8693 token-exchange grant: full behaviour set, V1–V5 vectors. `TokenVerifier`/`InMemoryVerifier`, `MayActChecker`/`AllowAllMayActChecker`, cross-realm gate, depth cap, actor-token + jti-replay, scope attenuation. |
| 4 — SpiceDB `may_act` | ✅ done | `SpiceDbMayActChecker` behind the `spicedb` feature: `CheckPermission(twn/agent:<actor>, "may_act_as", twn/<realm>:<subject>)` via a git dep on `sanguinehost/authzed-rs`. SpiceDB FALSE → `invalid_grant`; unreachable/schema-mismatch → `temporarily_unavailable`. `aim-server` wires it when `--features spicedb` + `AIM_SPICEDB_ENDPOINT`/`AIM_SPICEDB_PSK` set; else `AllowAllMayActChecker`. The deployed schema must define `permission may_act_as` on `twn/agent` — see `docs/SPICEDB-SCHEMA.md`. |
| 5 — Production hardening | ✅ done | `/readyz`, OIDC discovery (RFC 8414), env-driven verifier config (`AIM_TRUSTED_ISSUERS`/`AIM_AUDIENCE_REALMS`), `PostgresIdempotency` behind the `postgres` feature + wired into the binary (`AIM_DATABASE_URL`), per-source-IP rate limiting on `/oauth/token`. |
| 6 — v0.1.0 cut | 🔄 in progress | clippy clean (zero warnings: default + `postgres` + `spicedb`), `CHANGELOG.md` written, this status section, supply-chain CI + signed-image release pipeline. Pending: the `git tag v0.1.0`. |

Tests passing workspace-wide across `aim-core`, `aim-issuer`,
`aim-broker`, `aim-server`, `aim-client`, `aim-webui`.

---

## Phase 1 — `aim-core` primitives (M)

**Goal**: key custody + JWKS + ES256 signing primitives standalone.

- [x] `KeyStore` trait + `FileKeyStore` impl. Keys are PEM ES256 (P-256
  ECDSA). `zeroize` on drop.
- [x] `Jwks` builder: produce a valid RFC 7517 JWKS document. Each key
  has a `kid` derived from SHA-256(public key DER), truncated
  (RFC 7638 thumbprint).
- [x] Active key rotation: support multiple keys in the store, one
  marked "active" via filename convention (`*.active.pem`).
- [x] `JwtSigner`: thin wrapper over `jsonwebtoken::encode_with_key`
  enforcing `alg = ES256` and our `Header` shape (`kid` + `typ=JWT`).
- [x] `Claims` shape per RFC 8693 §4, with mandatory non-empty `aud`.
- [x] `ActChain` builder + parser per RFC 8693 §4.1.5 (nested
  objects, outermost = current). Reject flat-list inputs.
- [x] `IdempotencyStore` trait + `InMemoryIdempotency` impl + tests.

**Acceptance**: ≥ 30 unit tests across the surface. Sign-then-verify
round-trip with two different keys. JWKS output validated against a
reference parser. `cargo test -p aim-core` clean.

---

## Phase 2 — `aim-issuer` (initial agent identity) (S)

**Goal**: an operator can call `aim-server` to mint a brand-new agent
token (no exchange).

- [x] `AgentIssuer` trait + impl using `aim-core::JwtSigner`.
- [x] Configurable max TTL (default: 300s — mints are short-lived
  per RFC 8693 §5.3).
- [x] `aim-server` route: `POST /agents/{id}/tokens` (mesh-only,
  attestation-gated; v0.1.0 ships with a stub attestor that accepts
  any operator-realm caller).
- [x] Audit log row per issuance.

**Acceptance**: `curl` against the dev server with an operator JWT →
agent JWT back, verifying against AIM's own JWKS round-trip test.

---

## Phase 3 — `aim-broker` RFC 8693 grant (L)

**Goal**: AIM implements the token-exchange grant end-to-end.

- [x] Implement `POST /oauth/token` with `grant_type=token-exchange`.
- [x] Reject when `audience` is absent (mandatory, non-empty).
- [x] Encode chains in nested `act` per RFC 8693 §4.1.5; reject flat
  lists in inputs.
- [x] Preserve the top-level subject per RFC 8693 §4.1.6.
- [x] `Idempotency-Key` header required; cached response on replay;
  TTL ≥ 24h. Postgres-backed `IdempotencyStore` for multi-replica.
- [x] Cross-realm exchange default-deny. Allow-list via SpiceDB's
  `may_act_as` relation.
- [x] Configurable depth cap (default 3); `invalid_request` on
  overflow.
- [x] `resource` parameter honoured for downstream targets.
- [x] Agent-realm exchange MUST present `actor_token`.
- [x] Validate actor token shape (ES256, short TTL, `jti` for replay
  defence).
- [x] Default `issued_token_type = urn:ietf:params:oauth:token-type:jwt`.

**Acceptance**: V1–V5 test vectors pass. ≥ 50 broker tests covering
each behaviour. Round-trip: AIM → token → JWKS verification → realm
classification accepts.

---

## Phase 4 — SpiceDB `may_act` enforcement (M)

**Goal**: the `may_act` check in Phase 3 is wired to a real SpiceDB
via `authzed-rs`.

- [x] `SpiceDbMayActChecker` impl of the `MayActChecker` trait
  introduced in Phase 3.
- [x] Schema dependency: consumes the `twn-aim` SpiceDB schema (see
  `docs/SPICEDB-SCHEMA.md`).
- [x] Caching: per-call check, no caching at the broker; SpiceDB
  itself caches.
- [x] Failure semantics: SpiceDB unavailable → broker returns
  `temporarily_unavailable` (RFC 6749 §5.2 extension), NOT
  `invalid_grant`. Operators want to distinguish "you can't" from
  "we can't right now".

**Acceptance**: integration test against a local SpiceDB container
with the canonical schema. Allow + deny + unavailable paths.

---

## Phase 5 — Production hardening (M)

**Goal**: AIM is operationally ready.

- [x] OIDC discovery document at `/.well-known/openid-configuration`.
- [x] `GET /healthz` and `/readyz` (readyz checks DB + key store).
- [x] Postgres migrations.
- [x] Tracing: `tracing-subscriber` JSON output; OpenTelemetry export
  optional behind feature.
- [x] Rate limiting on `/oauth/token` (per-source-IP bucket).
- [x] Replay defence: `jti` cache for actor tokens with 5-min TTL.
- [x] Container image + a reproducible release build.

**Acceptance**: deploy to staging. Smoke test: 100 token
exchanges/sec for 60s, p99 < 100ms, zero errors.

---

## Phase 6 — v0.1.0 cut (S)

- [x] CHANGELOG.md
- [x] Supply-chain CI (Semgrep, CodeQL, cargo-deny, Scorecard).
- [x] Signed multi-arch release pipeline (GHCR + cosign + SBOM).
- [ ] Tagged release `v0.1.0`
- [ ] Public-facing docs.

---

## Deferred (post v0.1.0)

| What | Why deferred |
|---|---|
| Tenant-scoped SpiceDB schema | Multi-tenant axis; single-tenant ships first. |
| SPIFFE/WIMSE URI parsing as a standalone library | AIM uses inline parsing in v0.1.0. |
| Pluggable `AttestationVerifier` (TPM / WebAuthn) | v0.1.0 ships with a stub attestor. |
| CAE/SSF cascade revocation | Push-based invalidation; v0.1.0 is pull-only via short TTL. |
| Cross-domain SAML (`urn:...:saml2` token type) | Enterprise BYO-OIDC; deferred. |
| Refresh tokens (RFC 6749 §1.5) | RFC 8693 §1.1.5 says re-exchange is the renewal mechanism. |
| Long-running operator UI (account management, MFA) | Out of scope — peer human IdPs own those. |
| Dynamic JWKS fetch for peer issuers | v0.1.0 reads peer public keys from PEM files; dynamic JWKS + cache is the next step. |

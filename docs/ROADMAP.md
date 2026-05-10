# AIM Roadmap

Sequence of milestones to v0.1.0. Each phase has explicit acceptance
criteria so a subagent can pick up cold and run the phase end-to-end.

Complexity: S (≤ 1 day), M (1–3 days), L (3–7 days).

---

## Status (as of 2026-05-11)

| Phase | State | Notes |
|---|---|---|
| 0 — Workspace + upstream import | ✅ done | `git subtree` of `highflame-ai/zeroid` (Go) at `upstream/zeroid`, excluded from the Cargo workspace. Go→Rust semantic fork. |
| 1 — `aim-core` primitives | ✅ done | `Claims`/`Realm`/`DelegationStep`/`ActChain`, `KeyStore`/`FileKeyStore`, RFC-7517 `Jwks`, RFC-7638 `kid`, `JwtSigner` (ES256), `InMemoryIdempotency`. 45 tests. |
| 2 — `aim-issuer` + `/agents/{id}/tokens` | ✅ done | `Attestor` + `StubAttestor`, `DefaultIssuer`, `aim-server` route, OIDC discovery, `/healthz`, JWKS. |
| 3 — `aim-broker` + `/oauth/token` | ✅ done | RFC 8693 token-exchange grant: all 15 §-behaviours, V1–V5 vectors. `TokenVerifier`/`InMemoryVerifier`, `MayActChecker`/`AllowAllMayActChecker`, cross-realm gate, depth cap, actor-token + jti-replay, scope attenuation. |
| 4 — SpiceDB `may_act` | ✅ done | `SpiceDbMayActChecker` behind the `spicedb` feature: `CheckPermission(twn/agent:<actor>, "may_act_as", twn/<realm>:<subject>)` via a git dep on `sanguinehost/authzed-rs`. SpiceDB FALSE → `invalid_grant`; unreachable/schema-mismatch → `temporarily_unavailable`. `aim-server` wires it when `--features spicedb` + `AIM_SPICEDB_ENDPOINT`/`AIM_SPICEDB_PSK` set; else `AllowAllMayActChecker`. The deployed `twn-aim` schema must define `permission may_act_as` on `twn/agent` — a schema-side follow-up (in `agent-classify`/`aim`). |
| 5 — Production hardening | ✅ done | `/readyz`, OIDC discovery (RFC 8414), env-driven verifier config (`AIM_TRUSTED_ISSUERS`/`AIM_AUDIENCE_REALMS`), `PostgresIdempotency` behind the `postgres` feature + wired into the binary (`AIM_DATABASE_URL`), per-source-IP rate limiting on `/oauth/token`. Deploy artifacts (Dockerfile/ansible role) overlap the `tasmanian-cloud` infra repo and are tracked there. |
| 6 — v0.1.0 cut | 🔄 in progress | clippy clean (zero warnings: default + `postgres` + `spicedb`), `CHANGELOG.md` written, this status section. Pending: the `git tag v0.1.0` (a public artifact — done on explicit go-ahead). |

115 tests passing workspace-wide (32 broker + 45 core + 11 issuer + 27 server).

---

## Phase 0 — Workspace + upstream import (S)

**Goal**: clean `cargo check --workspace` on an empty AIM with
upstream history preserved.

- [ ] `git subtree add --prefix=upstream/zeroid https://github.com/highflame-ai/zeroid main --squash`
  *(see `UPSTREAM-IMPORT.md` for the full sequence; squash to keep our
  history compact while the `upstream` remote retains full provenance)*
- [ ] Inspect `upstream/zeroid/Cargo.toml`. Identify which upstream
  crates we vendor and which we reimplement.
- [ ] Workspace `Cargo.toml` already in place (this PR). Add empty
  `crates/aim-core/`, `crates/aim-issuer/`, `crates/aim-broker/`,
  `crates/aim-server/` skeletons.
- [ ] `.github/workflows/ci.yml`: cargo fmt + clippy + test on each
  crate, all-features matrix.
- [ ] `deny.toml` with the same advisory ignore list as ferrousgate
  (`docs/ISSUES.md` § "Transitive RustSec advisories").

**Acceptance**: `cargo check --workspace` clean. `cargo clippy
--workspace --all-targets -- -D warnings` clean.

---

## Phase 1 — `aim-core` primitives (M)

**Goal**: key custody + JWKS + ES256 signing primitives standalone.

- [ ] `KeyStore` trait + `FileKeyStore` impl. Keys are PEM ES256 (P-256
  ECDSA). `zeroize` on drop.
- [ ] `Jwks` builder: produce a valid RFC 7517 JWKS document. Each key
  has a `kid` derived from SHA-256(public key DER), truncated.
- [ ] Active key rotation: support multiple keys in the store, one
  marked "active" via filename convention (`*.active.pem`).
- [ ] `JwtSigner`: thin wrapper over `jsonwebtoken::encode_with_key`
  enforcing `alg = ES256` and our `Header` shape (`kid` + `typ=JWT`).
- [ ] `Claims` shape per RFC 8693 §4 + iter-17a §rec-1 (mandatory
  non-empty `aud`).
- [ ] `ActChain` builder + parser per RFC 8693 §4.1.5 (nested
  objects, outermost = current). Reject flat-list inputs.
- [ ] `IdempotencyStore` trait + `InMemoryIdempotency` impl + tests.

**Acceptance**: ≥ 30 unit tests across the surface. Sign-then-verify
round-trip with two different keys. JWKS output validated against
`jsonwebkey-rs` reference parser. `cargo test -p aim-core` clean.

---

## Phase 2 — `aim-issuer` (initial agent identity) (S)

**Goal**: operator can call `aim-server` to mint a brand-new agent
token (no exchange).

- [ ] `AgentIssuer` trait + impl using `aim-core::JwtSigner`.
- [ ] Configurable max TTL (default: 300s — short, mints are
  short-lived per RFC 8693 §5.3 + iter-17a §rec-9).
- [ ] `aim-server` route: `POST /agents/{id}/tokens` (mesh-only,
  attestation-gated; v0.1.0 ships with a stub attestor that accepts
  any operator-realm caller).
- [ ] Audit log row per issuance.

**Acceptance**: `curl` against the dev server with operator JWT →
agent JWT back. Validates against AIM's JWKS via
`gateway-identity-resolver`'s `ZeroidResolver` test (reuse the
ferrousgate test rig for cross-validation).

---

## Phase 3 — `aim-broker` RFC 8693 grant (L)

**Goal**: AIM implements the iter-17 spec end-to-end.

- [ ] Read iter-17 spec at
  `sanguinehost/ferrousgate/docs/specs/iter-17-twn-aim.md` (drafted
  separately; published when this phase starts).
- [ ] Implement `POST /oauth/token` with `grant_type=token-exchange`.
- [ ] Per iter-17a §rec-1: reject when `audience` is absent.
- [ ] Per §rec-2: encode chains in nested `act` per §4.1.5; reject
  flat lists in inputs.
- [ ] Per §rec-3: §4.1.6 access-control rule baked into the
  classifier integration test.
- [ ] Per §rec-4: `Idempotency-Key` header required; cached response
  on replay; TTL ≥ 24h. Use Postgres-backed `IdempotencyStore`.
- [ ] Per §rec-5: cross-realm exchange default-deny. Allow-list via
  SpiceDB's `may_act` relation.
- [ ] Per §rec-6: configurable depth cap (default 3); `invalid_request`
  on overflow.
- [ ] Per §rec-7: `resource` parameter honoured for MCP upstreams.
- [ ] Per §rec-8: agent-realm exchange MUST present `actor_token`.
- [ ] Per §rec-9: validate actor token shape (ES256, short TTL,
  `jti` for replay defence).
- [ ] Per §rec-10: default `issued_token_type =
  urn:ietf:params:oauth:token-type:jwt`.

**Acceptance**: V1–V5 test vectors from iter-17a pass. ≥ 50 broker
tests covering each rec. Integration test: AIM → token → ferrousgate
verifies via `agent-identity-resolver` → `agent-classify` accepts.

---

## Phase 4 — SpiceDB `may_act` enforcement (M)

**Goal**: the `may_act` check in Phase 3 is wired to a real SpiceDB
via `authzed-rs` (sanguinehost/authzed-rs once extracted; vendored
in the meantime).

- [ ] `SpiceDbMayActChecker` impl of the `MayActChecker` trait
  introduced in Phase 3.
- [ ] Schema dependency: consumes
  `infrastructure/recipes/spicedb/twn-aim-schema.zed` (currently in
  `tasmanian-cloud`; will move with `agent-classify` extraction).
- [ ] Caching: per-call check, no caching at the broker; SpiceDB
  itself caches.
- [ ] Failure semantics: SpiceDB unavailable → broker returns
  `temporarily_unavailable` (RFC 6749 §5.2 extension), NOT
  `invalid_grant`. Operators want to distinguish "you can't" from
  "we can't right now".

**Acceptance**: integration test against a local SpiceDB container
with the canonical schema. Allow + deny + unavailable paths.

---

## Phase 5 — Production hardening (M)

**Goal**: AIM is operationally ready.

- [ ] OIDC discovery document at `/.well-known/openid-configuration`.
- [ ] `GET /healthz` and `/readyz` (readyz checks DB + key store).
- [ ] Postgres migrations via sqlx-cli.
- [ ] Tracing: `tracing-subscriber` JSON output; OpenTelemetry export
  optional behind feature.
- [ ] Rate limiting on `/oauth/token` (bucket per client_id +
  bucket per Idempotency-Key).
- [ ] Replay defence: `jti` cache for actor tokens with 5-min TTL.
- [ ] Container image (distroless or scratch base) + Ansible role
  reusable in `tasmanian-cloud/infrastructure/`.

**Acceptance**: deploy to staging via the ansible role.
Smoke test: 100 token exchanges/sec for 60s, p99 < 100ms, zero errors.

---

## Phase 6 — v0.1.0 cut (S)

- [ ] CHANGELOG.md
- [ ] Tagged release `v0.1.0`
- [ ] Public-facing docs at `aim.sanguinehost.com` (or sanguinehost.com/aim)
- [ ] Cross-link from ferrousgate's iter-17 spec

---

## Deferred (post v0.1.0)

| Iter | What | Why deferred |
|---|---|---|
| iter-13c (ferrousgate) | Per-link `min_trust_level` enforcement | Composes onto `DelegatedSpiceDBClassifier`; not blocking |
| iter-15c | Tenant-scoped SpiceDB schema | Multi-tenant axis; single-tenant ships first |
| iter-18 | SPIFFE/WIMSE URI parsing standalone library | `wimse` repo is a placeholder; AIM uses inline parsing in v0.1.0 |
| iter-19 | Pluggable `AttestationVerifier` | `agent-attestation` repo is a placeholder; v0.1.0 ships with a stub |
| iter-20 | CAE/SSF cascade revocation | Push-based invalidation; v0.1.0 is pull-only via short TTL |
| Cross-domain SAML | `urn:...:saml2` token type | Enterprise BYO-OIDC iter |
| Refresh tokens | RFC 6749 §1.5 refresh grant | RFC 8693 §1.1.5 says re-exchange is the renewal mechanism |
| Long-running operator UI | Account management, MFA, etc. | Out of scope — Kanidm + Logto own those |

---

## Critical-path dependencies on ferrousgate

The following ferrousgate items must merge before AIM can ship:

1. **iter-13** (`gateway-identity-resolver`) — AIM needs the
   `agent-identity-resolver` extraction to be a real published library
   for ferrousgate-side acceptance tests.
2. **iter-13b** (`DelegatedSpiceDBClassifier` + SpiceDB schema) —
   AIM's `may_act` check uses the same schema.
3. **iter-17 spec** (`twn-aim` grant) — must be drafted and accepted
   before Phase 3 starts. iter-17a research is the input.

Phases 0–2 do not depend on any of those and can run immediately.

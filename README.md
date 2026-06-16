# AIM — Agent Identity Management

**Sanguinehost's Non-Human Identity (NHI) provider + RFC 8693
token-exchange broker.** Rust hard fork of
[`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid).

Issues `act`-chained ES256 JWTs with SPIFFE URI subjects, conforming
to the emerging [IETF WIMSE](https://datatracker.ietf.org/wg/wimse/)
workload-identity model. Targets the `Realm::Agent` taxonomy defined
in
[`ferrousgate` iter-13](https://github.com/sanguinehost/ferrousgate/blob/main/docs/specs/iter-13-identity-resolver.md)
and consumes the RFC 8693 design from
[`ferrousgate` iter-17a research](https://github.com/sanguinehost/ferrousgate/blob/main/docs/research/2026-05-09-rfc-8693-stripe-modeling.md).

---

## Where AIM sits

AIM is the **NHI issuer** in a three-realm identity model: customers
(external humans), operators (internal humans), and agents (NHI).
Customer and operator tokens come from **any OIDC-conformant peer
IdP** that exposes a JWKS endpoint; AIM owns the agent realm
exclusively and brokers token exchange across all three.

```
   Customer realm                Operator realm                Agent realm
   (external human)              (internal human)              (NHI)
        │                              │                            │
        ▼                              ▼                            ▼
  ┌──────────────────┐          ┌──────────────────┐         ┌───────────────┐
  │  External OIDC   │          │   Workforce IdP  │         │      AIM      │
  │   IdP (peer)     │          │      (peer)      │         │  (this repo)  │
  └────────┬─────────┘          └────────┬─────────┘         └───────┬───────┘
           │                             │                           │
           │   JWT (Customer)            │   JWT (Operator)          │  JWT with SPIFFE sub
           │   sub = customer:<id>       │   sub = operator:<id>     │  + nested act chain
           │                             │                           │
           ▼                             ▼                           ▼
                       ┌─────────────────────────────────┐
                       │  ferrousgate (MCP gateway)      │
                       │  - gateway-identity-resolver    │  (verifies AIM + peers via JWKS)
                       │  - gateway-classify             │  (realm-aware ACL)
                       │  - DelegatedSpiceDBClassifier   │  (walks the act chain)
                       └─────────────┬───────────────────┘
                                     │
                                     ▼
                                MCP upstream
```

The "External OIDC IdP" and "Workforce IdP" boxes are placeholders
for whatever conformant issuers your deployment trusts — e.g. an
external customer IdP for the customer realm, an internal directory
for the workforce, or both. AIM doesn't care which products fill
those roles; it cares about the **wire contract**: a JWT signed with
ES256/RS256/EdDSA whose `iss` resolves to a known JWKS, a stable
`sub`, and a non-empty `aud`.

AIM **does not** authenticate humans, manage passwords, do MFA
enrolment, or issue refresh tokens. Those are problems for the human
IdPs that sit alongside AIM in the diagram. AIM mints **agent**
identity and brokers **machine-to-machine** delegation chains
(RFC 8693).

## Two responsibilities in one binary

1. **Agent IdP (NHI provider).** Mints initial agent identity: a
   SPIFFE URI `sub` (`spiffe://<trust-domain>/agent/<id>`), an ES256
   signature, a short TTL (≤ 300 s by default), and a unique `jti`.
2. **RFC 8693 token-exchange broker.** Implements the token-exchange
   grant — `subject_token` (from any trusted peer issuer) +
   `actor_token` (agent self-assertion) → composite token with nested
   `act` chain per RFC 8693 §4.1.5.

## What's in the box

- `aim-core` — primitives: ES256 signing, JWKS, RFC 7638 `kid`,
  `Claims`/`Realm`/`ActChain`, idempotency-store trait.
- `aim-issuer` — initial agent-token issuance (no exchange);
  attestation gate.
- `aim-broker` — RFC 8693 grant: idempotency cache, subject/actor
  verification, cross-realm gate, depth cap, scope attenuation,
  SpiceDB-backed `may_act` check.
- `aim-server` — axum HTTP binary: `/oauth/token`, `/agents/{id}/tokens`,
  `/verify`, `/healthz`, `/readyz`, `/.well-known/openid-configuration`,
  `/.well-known/jwks.json`.
- `aim-client` — typed Rust SDK over the HTTP surface.
- `aim-webui` — operator console at `/admin/*` (dashboard, JWT
  inspector, mint/exchange/verify playground, key rotation, config
  view). Optional behind the `webui` feature.

See `docs/ARCHITECTURE.md` for the crate-by-crate breakdown,
`docs/INTEGRATIONS.md` for deployment scenarios, and
`docs/SPICEDB-SCHEMA.md` for the `may_act` schema design and
operational workflow.

## Hard-fork lineage

Upstream:
[`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid).
Apache-2.0. The upstream provided:

- ES256 JWT issuance with SPIFFE URI subjects
- `act`-chain composition per RFC 8693 §4.1
- `delegation_depth` policy counter
- JWKS serving + key rotation

AIM extends with:

- Audience enforcement (mandatory; reject when absent — iter-17a §rec-1)
- `Idempotency-Key` header on token-exchange (iter-17a §rec-4)
- Default-deny cross-realm exchange (iter-17a §rec-5; rejects a
  customer-realm subject minting an operator-audience token)
- Configurable depth cap (default 3 per iter-17a §rec-6)
- `urn:ietf:params:oauth:token-type:jwt` as default `issued_token_type`
  (iter-17a §rec-10)
- SpiceDB-backed `may_act` enforcement (consumes the `twn-aim` schema
  documented in `docs/SPICEDB-SCHEMA.md`)
- Operator console (`aim-webui`) and typed Rust SDK (`aim-client`),
  neither of which has an upstream counterpart.

## License

Apache-2.0. Matches upstream.

## Status

**v0.1.0 cut in progress.** Rust port is feature-complete across
Phases 1–5 (`docs/ROADMAP.md`). Release pipeline + supply-chain CI
landed in PR #2; the Go upstream source was vendored as a `git
subtree` during the porting work and removed once the port reached
feature parity — see `NOTICE.md` for attribution and
`docs/UPSTREAM-IMPORT.md` for the historical note.

## Related repos

- [`sanguinehost/ferrousgate`](https://github.com/sanguinehost/ferrousgate)
  — the MCP gateway. Verifies AIM-issued tokens via
  `gateway-identity-resolver`; enforces ACL via `gateway-classify` +
  SpiceDB.
- `sanguinehost/agent-identity-resolver` *(planned)* — extracted from
  ferrousgate's `gateway-identity-resolver` crate once iter-13 lands.
- `sanguinehost/agent-classify` *(planned)* — extracted from
  ferrousgate's `gateway-classify`.
- `sanguinehost/agent-memory` *(planned)* — extracted from
  `gateway-memory` + `gateway-memory-backend`.
- `sanguinehost/authzed-rs` *(planned)* — extracted from ferrousgate's
  vendored SpiceDB client.

## Development

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings   # zero warnings

# Postgres-backed idempotency (the in-memory store is the default):
cargo check  -p aim-server  --features postgres
cargo test   -p aim-broker  --features postgres -- --ignored   # needs DATABASE_URL

# Operator console at /admin/* (server-rendered Rust; behind the proxy
# that injects X-Caller-Realm: Operator). Baked into the release Docker
# image; for local cargo runs:
cargo run -p aim-server --features "postgres,webui"
```

### Local stack (AIM + Postgres) via Docker

```bash
make dev          # generates dev-keys/dev.active.pem, then `docker compose up --build`
# AIM is now on http://localhost:8443
curl localhost:8443/healthz
curl localhost:8443/.well-known/openid-configuration
make down          # tear down + drop the pg volume
```

`make dev-keys` writes an ES256 (PKCS#8) signing key to
`dev-keys/dev.active.pem`. That directory is git-ignored — never commit
a private key. The compose file mounts it read-only at `/keys` and
points `AIM_DATABASE_URL` at the bundled Postgres.

`Cargo.lock` is committed (aim-server is an application; the Docker
build uses `--locked`).

See `make help` for the rest of the targets.

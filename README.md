# AIM — Agent Identity Management

**Sanguinehost's agent IdP + RFC 8693 token-exchange broker.** Rust hard
fork of [`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid).

Issues `act`-chained ES256 JWTs with SPIFFE URI subjects. Targets the
`Realm::Agent` taxonomy defined in
[`ferrousgate` iter-13](https://github.com/sanguinehost/ferrousgate/blob/main/docs/specs/iter-13-identity-resolver.md)
and consumes the RFC 8693 design from
[`ferrousgate` iter-17a research](https://github.com/sanguinehost/ferrousgate/blob/main/docs/research/2026-05-09-rfc-8693-stripe-modeling.md).

---

## Where AIM sits

```
   Customer (human)              Operator (human)              Agent (NHI)
        │                              │                            │
        ▼                              ▼                            ▼
  ┌───────────┐                ┌───────────┐               ┌───────────────┐
  │   Logto   │                │  Kanidm   │               │      AIM      │
  │  (peer)   │                │  (peer)   │               │  (this repo)  │
  └─────┬─────┘                └─────┬─────┘               └───────┬───────┘
        │                            │                             │
        │       JWT (Customer)       │     JWT (Operator)          │  JWT with SPIFFE sub
        │       customer:<sub>       │     operator:<sub>          │  + nested act chain
        │                            │                             │
        ▼                            ▼                             ▼
                       ┌─────────────────────────────┐
                       │  ferrousgate                │
                       │  - gateway-identity-resolver│  (verifies AIM/Logto/Kanidm)
                       │  - gateway-classify         │  (Realm-aware ACL)
                       │  - DelegatedSpiceDBClassifier│ (walks act chain)
                       └─────────────┬───────────────┘
                                     │
                                     ▼
                                MCP upstream
```

AIM is **not** a fork of Logto or Kanidm. Logto and Kanidm are *peer
issuers* that ferrousgate's resolver also accepts; AIM owns the agent
realm exclusively.

## Two responsibilities in one binary

1. **Agent IdP.** Mints initial agent identity (SPIFFE URI subject,
   ES256 signature, short TTL).
2. **RFC 8693 token-exchange broker.** Implements the token-exchange
   grant: `subject_token` (Logto/Kanidm/AIM) + `actor_token` (agent
   self-assertion) → composite token with nested `act` chain. Was
   originally tracked as `twn-aim` in ferrousgate's deferred iter-16/17
   plan; consolidated here.

## Hard-fork lineage

Upstream: [`highflame-ai/zeroid`](https://github.com/highflame-ai/zeroid).
Apache-2.0. The upstream provides:

- ES256 JWT issuance with SPIFFE URI subjects
- `act`-chain composition per RFC 8693 §4.1
- `delegation_depth` policy counter
- JWKS serving + key rotation

AIM extends with:

- Audience enforcement (mandatory; reject when absent — iter-17a §rec-1)
- `Idempotency-Key` header on token-exchange (iter-17a §rec-4)
- Default-deny cross-realm exchange (iter-17a §rec-5; rejects
  customer-realm subject minting operator-audience tokens)
- Configurable depth cap (default 3 per iter-17a §rec-6)
- `urn:ietf:params:oauth:token-type:jwt` as default `issued_token_type`
  (iter-17a §rec-10)
- SpiceDB-backed `may_act` enforcement (consumes
  `infrastructure/recipes/spicedb/twn-aim-schema.zed` from iter-13b)

## License

Apache-2.0. Matches upstream.

## Status

**v0.1.0 cut in progress.** Rust port is feature-complete across
Phases 1–5 (`docs/ROADMAP.md`); release pipeline + supply-chain CI
landed in PR #2. The Go upstream source was vendored as a
`git subtree` during the porting work and removed once the port
reached feature parity — see `NOTICE.md` for attribution and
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

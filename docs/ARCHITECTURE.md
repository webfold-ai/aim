# AIM Architecture

AIM is a **Non-Human Identity (NHI) provider** with two
responsibilities in one binary:

1. **Agent IdP** — mints initial agent identity (`Realm::Agent` per
   `ferrousgate` iter-13). The subject is a SPIFFE URI per the
   emerging IETF WIMSE workload-identity model; the signature is
   ES256.
2. **RFC 8693 token-exchange broker** — accepts a subject token from
   any trusted peer issuer (customer or operator realm) plus an agent
   actor token, and issues a composite token with a nested `act`
   chain.

This document describes how those two responsibilities are split into
crates, what each crate does, and how a request flows from
`POST /oauth/token` to a returned JWT. For deployment topologies and
integration scenarios, see `docs/INTEGRATIONS.md`. For the SpiceDB
`may_act` schema, see `docs/SPICEDB-SCHEMA.md`.

---

## Identity model

AIM operates over a three-realm taxonomy lifted from ferrousgate's
iter-13 work:

| Realm | Who | Authenticated by | Subject shape |
|---|---|---|---|
| `Customer` | External human end-users | Any conformant OIDC IdP (peer issuer) | `customer:<opaque id>` |
| `Operator` | Internal humans / workforce | Any conformant OIDC IdP (peer issuer) | `operator:<opaque id>` |
| `Agent` | NHI / workloads / AI agents | **AIM** (this repo) | `spiffe://<trust-domain>/agent/<id>` |
| `Anonymous` | Pre-auth callers | n/a | n/a |

The realm taxonomy is enforced at three layers:

- **At issuance** — AIM mints only `Agent`-realm tokens.
- **At verification** — realm is derived from the `iss` URL of an
  incoming token (the `(issuer, realm)` map is operator-controlled
  config; tokens never self-assert their realm).
- **At cross-realm exchange** — the broker rejects subject/audience
  combinations that cross realm boundaries unless explicitly allowed
  via SpiceDB's `may_act_as` relation.

This separation means AIM is **vendor-agnostic** about which products
fill the customer and operator IdP roles: any OIDC issuer that
publishes a JWKS and signs JWTs with ES256/RS256/EdDSA can be
configured as a trusted peer.

---

## Crate layout

```
aim/
├── crates/
│   ├── aim-core/          Key custody, JWKS, ES256 signing primitives
│   ├── aim-issuer/        Initial agent-token issuance (no exchange)
│   ├── aim-broker/        RFC 8693 token-exchange grant
│   ├── aim-server/        axum HTTP binary; wires everything together
│   ├── aim-client/        Typed Rust SDK over the HTTP surface
│   └── aim-webui/         Operator console at /admin/* (optional)
└── docs/
```

### `aim-core` — primitives

| Surface | Responsibility |
|---|---|
| `KeyStore` trait | Load + access ES256 private keys with `zeroize::Zeroize` semantics. Implementations: `FileKeyStore`, `EnvKeyStore`, future `KmsKeyStore`. |
| `Jwks` | Build a JWKS document from the active key set; rotate per policy. |
| `JwtSigner` | Sign `Claims` → JWT string. Wraps `jsonwebtoken::encode` with AIM's required header (`alg=ES256`, `kid` from active key). |
| `Claims` | Strongly-typed claim shape: `iss`, `sub` (SPIFFE URI), `aud` (`Vec<String>`, mandatory non-empty per iter-17a §rec-1), `exp`, `iat`, `nbf`, `scope`, `act`, `jti`, `may_act`. |
| `ActChain` | RFC 8693 §4.1.5 nested `act` builder + parser. Outermost = current actor; deepest = oldest. Flat lists are non-conformant. |
| `IdempotencyStore` trait | TTL-bounded cache for `Idempotency-Key` (per iter-17a §rec-4). Implementations: `InMemoryIdempotency`, `PostgresIdempotency`. |

### `aim-issuer` — initial agent identity

Mints a token that *is* an agent (no upstream subject). Call sites:
- An agent self-registers via attestation (`POST /agents`, future iter — §Deferred)
- A bootstrap script issues an operator-attested agent for development

Public surface:

```rust
pub struct AgentIssueRequest {
    pub spiffe_id: String,    // spiffe://tas.twn.network/agent/<id>
    pub aud: Vec<String>,     // mandatory, non-empty
    pub scope: Option<String>,
    pub ttl: Duration,        // capped at issuer-policy max
    pub may_act: Option<MayActPrincipal>,
}

pub struct AgentIssueResponse {
    pub jwt: String,
    pub kid: String,
    pub jti: String,
    pub expires_at: SystemTime,
}

#[async_trait::async_trait]
pub trait AgentIssuer: Send + Sync {
    async fn issue(&self, req: AgentIssueRequest) -> Result<AgentIssueResponse, IssueError>;
}
```

### `aim-broker` — RFC 8693 grant

The bulk of AIM. Implements iter-17 (the `accepted` spec at
`sanguinehost/ferrousgate/docs/specs/iter-17-twn-aim.md`).

Flow for a token-exchange request:

```
POST /oauth/token
  grant_type = urn:ietf:params:oauth:grant-type:token-exchange
  subject_token, subject_token_type
  actor_token, actor_token_type
  audience  (mandatory per iter-17a §rec-1)
  resource  (optional but recommended for MCP upstreams)
  scope     (attenuated — never broader than subject's)
  Idempotency-Key header (mandatory per §rec-4)

  ↓

[1] Idempotency check  (return cached response on key hit)

  ↓

[2] Validate subject_token via IdentityResolver (delegated to a
    locally-bundled mini-resolver — same shape as
    sanguinehost/agent-identity-resolver but feature-gated for
    self-sufficiency in the broker binary)

  ↓

[3] Validate actor_token (must be Realm::Agent; signature; exp; jti)

  ↓

[4] Cross-realm check (default deny per §rec-5):
    Customer subject + Operator audience → reject (invalid_target)
    Operator subject + Customer audience → reject

  ↓

[5] Depth check (default 3 per §rec-6):
    if existing act chain depth + 1 > max_depth → invalid_request

  ↓

[6] may_act check via SpiceDB:
    permission may_act_as on subject's resource → required for
    actor's claimed identity

  ↓

[7] Scope attenuation (never broader than subject's scope; intersect
    with policy-allowed scopes for the audience)

  ↓

[8] Mint composite token:
    sub = subject_token.sub  (top-level subject preserved per RFC §4.1.6)
    iss = AIM
    aud = requested audience (echoed)
    act = nest current actor's identity inside any prior act chain

  ↓

[9] Cache response under Idempotency-Key (TTL ≥ 24h per §rec-4)

  ↓

Response: { access_token, issued_token_type=urn:...:jwt, token_type=Bearer, expires_in, scope }
```

### `aim-server` — HTTP surface

axum binary exposing:

| Route | Purpose | Public? |
|---|---|---|
| `POST /oauth/token` | Token issuance + token-exchange | Yes (Cloudflare-fronted) |
| `GET /.well-known/openid-configuration` | OIDC discovery (issuer URL, JWKS URI, supported grants) | Yes |
| `GET /.well-known/jwks.json` | Public keyset | Yes |
| `POST /agents` | Agent registration (attestation-gated) | Internal mesh only |
| `GET /healthz` | Liveness | Public, no auth |
| `GET /readyz` | Readiness (DB + key store) | Internal mesh only |

Configuration via env (no global mutable state inside the binary).
Key env vars: `AIM_ISSUER_URL`, `AIM_KEY_STORE_PATH`, `AIM_DB_URL`,
`AIM_SPICEDB_ENDPOINT`, `AIM_SPICEDB_PSK`, `AIM_MAX_DEPTH`.

---

## Why AIM doesn't verify the tokens it issues

A common confusion: AIM doesn't verify AIM-issued tokens at runtime —
that's `gateway-identity-resolver`'s job (in ferrousgate, soon
`sanguinehost/agent-identity-resolver`). The boundary:

- AIM issues tokens; consumers verify them via JWKS.
- AIM has its own internal `TokenVerifier` for **subject tokens it
  accepts during exchange** — peer-IdP tokens (any conformant OIDC
  issuer the operator configures as trusted) and AIM-issued agent
  tokens used as the subject in chained exchanges. This verifier is
  private to AIM and is not the same code as the public
  `agent-identity-resolver` library, though it follows the same
  contract and may share code in a future iter (deferred).

The asymmetry keeps AIM independently deployable: a clean AIM binary
has no dependency on ferrousgate or its crates.

---

## Data flow at request time

```
                  ┌─────────────────────────────────────────────┐
Customer / Agent  │  Cloudflare → WAF → AIM /oauth/token         │
                  │                                              │
                  │    aim-server                                 │
                  │     ├── decode form params                    │
                  │     ├── extract Idempotency-Key header        │
                  │     │                                          │
                  │     ├──► IdempotencyStore.get(key)             │
                  │     │     └─ cache hit? return cached JWT     │
                  │     │                                          │
                  │     ├──► aim-broker.exchange(...)              │
                  │     │     ├── validate subject_token (peer-IdP or AIM JWKS)
                  │     │     ├── validate actor_token (AIM-signed)
                  │     │     ├── enforce realm policy (default-deny cross-realm)
                  │     │     ├── enforce depth cap                
                  │     │     ├── SpiceDB may_act check (via authzed-rs)
                  │     │     ├── attenuate scope                  
                  │     │     └── aim-core.JwtSigner.sign(claims)  
                  │     │                                          
                  │     ├──► IdempotencyStore.put(key, response, TTL)
                  │     │                                          
                  │     └── audit_events row → Postgres            │
                  │                                                │
                  │  Response: { access_token, ... }               │
                  └─────────────────────────────────────────────────┘
```

---

## Storage

| Data | Store | Why |
|---|---|---|
| Active signing keys | Filesystem (`AIM_KEY_STORE_PATH`) or KMS | Hardware-backed in production; file for dev |
| Issued-token audit log | Postgres `aim.audit_events` | Operator query + compliance |
| Idempotency cache | Postgres `aim.idempotency` | Persistence across restarts; 24h+ TTL |
| Agent registrations | Postgres `aim.agents` | Long-lived; SPIFFE URI is primary key |
| Revocation list (future iter-20) | Postgres `aim.revocations` | Append-only |

No Valkey/Redis dependency: Postgres covers cache + state with
acceptable latency (single-region deployment, < 5ms p99).

---

## What's deliberately NOT in AIM

- **Login UI / password reset / MFA enrolment** — those belong to the
  human IdPs that AIM accepts as peer issuers. AIM consumes their
  JWTs; it doesn't authenticate humans.
- **OIDC client management UI** — out of scope; clients register via
  config file or admin API.
- **Long-lived refresh tokens** — short-lived JWTs only. Re-exchange
  is the renewal mechanism per RFC 8693 §1.1.5.
- **Cross-domain SAML** — `urn:...:saml2` token type listed in RFC
  8693 §3 but not implemented; deferred to enterprise iter.
- **Webhooks for revocation** — iter-20 (CAE/SSF cascade revocation)
  is the deferred work that adds this.

---

## See also

- `docs/ROADMAP.md` — milestone sequence
- `docs/INTEGRATIONS.md` — deployment topologies + integration patterns
- `docs/SPICEDB-SCHEMA.md` — `.zed` schema, `may_act` design, ops workflow
- `docs/UPSTREAM-IMPORT.md` — historical note on the upstream subtree
- `sanguinehost/ferrousgate/docs/specs/iter-13-identity-resolver.md`
- `sanguinehost/ferrousgate/docs/specs/iter-13b-spicedb-agent-schema.md`
- `sanguinehost/ferrousgate/docs/specs/iter-17-twn-aim.md` *(to be drafted)*
- iter-17a research: `sanguinehost/ferrousgate@docs/iter-17a-rfc8693-stripe-research/docs/research/2026-05-09-rfc-8693-stripe-modeling.md`

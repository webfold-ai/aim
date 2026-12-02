# AIM Integrations — Deployment Topologies and Scenarios

A field guide for wiring AIM into a real system. Covers the common
deployment shapes, the tools AIM expects to talk to (and the wire
contracts it uses to do it), and worked-example scenarios for the
NHI patterns AIM was built for.

The shape of AIM's external surface, restated for orientation:

| Surface | Direction | Contract |
|---|---|---|
| `POST /agents/{id}/tokens` | inbound | mesh-only; mints agent tokens |
| `POST /oauth/token` | inbound | RFC 8693 token-exchange grant |
| `POST /verify` | inbound | convenience JWT introspection |
| `GET /.well-known/openid-configuration` | inbound | RFC 8414 discovery |
| `GET /.well-known/jwks.json` | inbound | RFC 7517 keyset |
| `GET /healthz` / `/readyz` | inbound | probes |
| `/admin/*` | inbound | operator console (optional, behind `webui` feature) |
| Peer OIDC IdPs | **outbound** | only the JWKS URLs of issuers listed in `AIM_TRUSTED_ISSUERS`, polled lazily for verification |
| SpiceDB | outbound | gRPC `CheckPermission`; one round-trip per `/oauth/token` call |
| Postgres | outbound | idempotency cache + audit (with `postgres` feature) |

Nothing else. AIM doesn't push to webhooks, doesn't dial back to
peer IdPs for "user info," doesn't open a websocket to anywhere. The
network policy at the deploy edge can be tight: outbound HTTPS to
peer IdP JWKS endpoints, outbound gRPC to SpiceDB, outbound to
Postgres. Done.

---

## 1 · Reference deployment topologies

Pick the one that matches your blast-radius tolerance.

### 1.1 · Single-node dev — `make dev`

```
┌──────────────────────────────────────────────────────────┐
│  docker compose                                          │
│  ├── aim-server  :8443                                   │
│  └── postgres    :5432  (idempotency only)               │
└──────────────────────────────────────────────────────────┘
```

What it covers: agent self-issuance, agent→agent exchange, the
operator console. What it doesn't: peer-IdP verification (no
`AIM_TRUSTED_ISSUERS`), `may_act_as` enforcement (`AllowAll` stub).
Useful for the first 30 minutes; useless for security testing.

### 1.2 · Mesh-fronted production

```
                  ┌──────── public internet ────────┐
                                       │
                                       ▼
                  ┌──────────────────────────────────┐
                  │  Edge proxy / WAF                │
                  │  - TLS termination               │
                  │  - injects X-Forwarded-For       │
                  │  - blocks /admin/* + /agents/*   │
                  └──────────────┬───────────────────┘
                                 │
                                 ▼
                  ┌──────────────────────────────────┐
                  │  AIM mesh (NetBird / Tailscale / │
                  │  Consul Connect / your VPC)      │
                  │                                  │
                  │  ┌────────────┐  ┌────────────┐  │
                  │  │ aim-server │  │ aim-server │  │ ← horizontally scaled
                  │  └─────┬──────┘  └─────┬──────┘  │
                  │        │               │         │
                  │        ▼               ▼         │
                  │  ┌────────────┐  ┌────────────┐  │
                  │  │  Postgres  │  │  SpiceDB   │  │
                  │  │ (HA pair)  │  │ (gRPC PSK) │  │
                  │  └────────────┘  └────────────┘  │
                  └──────────────────────────────────┘
                                 │
                  ┌──────────────┴─────────────┐
                  │  Workforce mesh (operators)│
                  │  ─ proxy injects           │
                  │    X-Caller-Realm: Operator│
                  │    X-Caller-Id: <id>       │
                  └────────────────────────────┘
                                 │
                                 ▼
                  ┌──────────────────────────────────┐
                  │  Downstream gateway /            │
                  │  resource server                 │
                  │  ─ verifies AIM tokens via JWKS  │
                  │  ─ enforces ACL via SpiceDB      │
                  └──────────────────────────────────┘
                                 │
                                 ▼
                            MCP upstream
```

What's at each layer:

- **Edge proxy / WAF.** TLS, rate-limit, geoblock, anything you
  already do for the rest of your stack. It's the only exposure of
  `POST /oauth/token`, `GET /.well-known/*`, `GET /healthz`. Block
  `/admin/*` and `/agents/{id}/tokens` here; they have no business on
  the public internet.
- **AIM mesh.** Mutual TLS between meshed services (NetBird,
  Tailscale, Consul Connect, AWS VPC + security groups — whichever
  matches your platform). This is the trust boundary that makes the
  `X-Caller-Realm: Operator` header credible: the only callers that
  can reach `/admin/*` and `/agents/*` are those the mesh
  authenticates.
- **Postgres.** Shared across `aim-server` replicas for the
  idempotency cache (otherwise replicas would diverge on idempotent
  replay). Standard HA pair (primary + replica with sync) is plenty.
- **SpiceDB.** Single instance for a single-region deploy;
  CockroachDB-backed cluster for multi-region. Connection is gRPC
  with a preshared key. See `docs/SPICEDB-SCHEMA.md` for what schema
  it needs to hold.
- **Workforce mesh.** The operator-console path. The proxy in front
  of `/admin/*` is responsible for authenticating an operator
  (browser session, mTLS cert, SSO assertion — your call) and
  injecting `X-Caller-Realm: Operator` + `X-Caller-Id: <id>` into
  every request that flows through. AIM trusts those headers
  exactly because the mesh + the proxy trust them; never expose
  `/admin/*` without that injection.

### 1.3 · Multi-region

AIM itself is stateless beyond Postgres + SpiceDB. To go
multi-region:

- Per-region `aim-server` deployment.
- Per-region Postgres OR a single Postgres with read replicas (the
  idempotency cache tolerates a few seconds of replication lag — the
  TTL is ≥ 24 h, so a stale read just means a slightly longer
  cache-hit window).
- Single global SpiceDB cluster (CockroachDB-backed; SpiceDB ZedTokens
  give you read-your-writes consistency across regions).
- Each region's `aim-server` advertises a region-scoped `iss`
  (`https://aim-us-east.example`, `https://aim-eu-west.example`) so
  downstream verifiers can pin a region; or a single global `iss`
  fronted by a routing layer if you want region transparency.

The ROADMAP's tenant-scoped-schema work covers the multi-tenant axis
on top of this; multi-region is operationally cheap once that lands.

---

## 2 · Peer IdP integration (customer + operator realms)

AIM accepts subject tokens from peer issuers via the
`AIM_TRUSTED_ISSUERS` env var. The wire contract:

- The issuer publishes a JWKS at a stable URL (typically
  `https://<issuer>/.well-known/jwks.json` or the `jwks_uri` in its
  OIDC discovery doc).
- Tokens are signed with **ES256**, **RS256**, or **EdDSA**. The
  signing alg goes in the JWT header; AIM resolves the verification
  key by `kid`.
- The token's `iss` claim matches the URL configured in
  `AIM_TRUSTED_ISSUERS` exactly (case-sensitive, no trailing-slash
  normalisation — AIM is strict here on purpose).
- The token has a non-empty `aud` claim. AIM doesn't enforce a
  specific value at peer-verification time, but the exchange flow
  checks it later.

Any OIDC-conformant IdP fits. The interesting axis is **what shape of
`sub` the IdP emits** — AIM uses the `sub` as the top-level subject
of the composite token (RFC 8693 §4.1.6), so it ends up in the
delegation chain that downstream gateways audit.

### 2.1 · Customer-realm IdP

```
AIM_TRUSTED_ISSUERS=https://customer-idp.example=Customer=/etc/aim/customer-idp.pem
```

The PEM file is the issuer's public key (or a single key from its
JWKS). For a JWKS with rotation, point to the most recent active
key; on rotation, update the file and SIGHUP `aim-server` (Phase 5b
will pull JWKS dynamically, removing the file).

When this is set up:

- A token signed by `customer-idp.example` with `sub: customer:42`
  is accepted as `Realm::Customer`.
- That token can be used as `subject_token` in `POST /oauth/token`
  with an agent's actor token to mint a composite "agent-acting-as-
  customer-42" credential.

### Webfold browser identity verification

Set `AIM_BROWSER_OIDC_TRUST_FILE` on the AIM instance serving the Webfold identity
adapter. The file contains `issuer` (the exact issuer from OIDC discovery),
`audience` (the Webfold browser OAuth client ID), and `jwks` (the issuer's
published public JSON key set). Roll the trust file with the issuer's key rotation.
The profile accepts RS256 signing keys by key ID and enforces the single
configured audience. Use the verified principal alongside Webfold's account
resolver for tenant membership and product authorization. The browser profile
grants no scopes and is available through `POST /verify`.

### 2.2 · Operator-realm IdP

Same shape:

```
AIM_TRUSTED_ISSUERS=…;https://workforce-idp.example=Operator=/etc/aim/workforce-idp.pem
```

Operator-realm tokens authorise mesh-local minting at
`/agents/{id}/tokens` (the `X-Caller-Realm: Operator` shortcut) and
participate in operator→agent exchange.

### 2.3 · Audience-realm mapping

A token's `iss` decides the **subject** realm. The `audience` of the
exchange request decides the **target** realm. Default-deny
cross-realm means a customer-realm subject can't mint a token bound
to an operator-realm audience unless SpiceDB says it `may_act_as`
that operator. Configure the audience→realm map separately:

```
AIM_AUDIENCE_REALMS=https://operator-tool.example=Operator;https://customer-portal.example=Customer
```

Audiences not listed are treated as generic resources — the
cross-realm gate doesn't fire.

---

## 3 · SpiceDB integration

See `docs/SPICEDB-SCHEMA.md` for the schema design. The wire-side
integration is:

```
AIM_SPICEDB_ENDPOINT=spicedb.internal:50051
AIM_SPICEDB_PSK=<preshared-key>
```

Built with `--features spicedb`. AIM opens a long-lived gRPC channel
on startup; a connect failure here is **fatal** (fail loud, not fail
open — there is no path to enforce `may_act` without SpiceDB
present). For dev environments without SpiceDB, build without the
feature: AIM falls back to `AllowAllMayActChecker`, which is **not
enforcing** and logs a startup warning.

### 3.1 · Schema deployment

A separate operational concern from AIM. The canonical pattern:

1. Schema lives in `infrastructure/recipes/spicedb/twn-aim-schema.zed`
   (a separate infra repo or the AIM repo's release artefact).
2. `zed schema write` runs in a CI job gated to the staging or
   prod context.
3. AIM only reads from SpiceDB; it doesn't mutate the schema or the
   relationship graph.

If AIM is being deployed at the same time as a schema change, deploy
**the schema first**, verify with a `zed permission check`, then
roll AIM. Doing it the other way around guarantees a transient
`temporarily_unavailable` window.

### 3.2 · Relationship writes

Out of band, by whatever consent / provisioning flow grants an agent
the right to act for a customer or operator. Patterns:

- **Customer self-service.** A "connect agent" button in the
  customer-facing UI calls a backend that writes
  `twn/customer:cust-123 may_act_by twn/agent:agent-svc-7`.
- **Operator-approved.** An operator console (separate from AIM's)
  approves grant requests; the approval handler writes the
  relationship.
- **Provisioning script.** Bulk-write for initial setup or
  migration; one-shot `zed relationship bulk` of an NDJSON file.

AIM doesn't take a position on which pattern you use. The only
contract is that *somebody* has written the rows by the time the
exchange flow needs them.

---

## 4 · Downstream gateways / MCP integration

AIM's tokens are designed to be verified **downstream**, not by AIM.
The verifier — your gateway, resource server, or a dedicated
identity-resolver library — does:

1. Fetch the issuer's JWKS (`https://aim.example/.well-known/jwks.json`).
2. Validate the signature, `exp`, `nbf`, `aud`.
3. Resolve the realm via the operator-controlled `(issuer, realm)`
   map.
4. Walk the `act` chain (RFC 8693 §4.1.5) — outermost = current
   actor, deepest = oldest. Each nested layer is its own
   `Principal` for audit purposes.
5. Hand the resulting `Principal` to whatever classifier / ACL
   enforces the actual access decision.

AIM itself doesn't enforce access — it issues identity. The gateway
enforces. Keep the layering crisp: AIM doesn't know what MCP server
the token is going to; the gateway doesn't know how the token was
minted.

### 4.1 · MCP server consumption

An MCP server typically doesn't verify JWTs itself; the gateway in
front of it does, and forwards a resolved `Principal` header (or a
shorter introspected token). If your MCP server *does* verify JWTs,
the wire contract is identical to any OAuth resource server:

```
Authorization: Bearer <AIM-issued JWT>
```

The `aud` claim contains the MCP server's URL or a logical name
(`resource` parameter at exchange time controls it). The MCP server
verifies via AIM's JWKS:

```
GET https://aim.example/.well-known/jwks.json
```

Cache the JWKS for 5–10 minutes (AIM's discovery doc sets
`cache-control: public, max-age=600`).

### 4.2 · Reading the `act` chain

For audit / observability, the MCP server (or its sidecar) walks the
`act` claim:

```json
{
    "iss":  "https://aim.example",
    "sub":  "customer:42",
    "aud":  ["https://mcp.example"],
    "exp":  …,
    "iat":  …,
    "jti":  …,
    "act":  {
        "sub": "spiffe://example.org/agent/ops-bot-7",
        "iss": "https://aim.example"
    }
}
```

Reads as "customer 42, currently being acted-for by agent ops-bot-7."
Nested deeper, you'd see `act.act.sub` etc. for chained delegations.
The `aim-client::Principal` shape (and the operator console's
inspector view) flatten this into a `Vec<DelegationStep>` for
readability.

---

## 5 · Scenarios

Worked examples of the patterns AIM was built for. Each scenario
lists the realms involved, the wire calls, and the resulting
composite token shape.

### Scenario A — Bootstrap an agent identity

**Goal:** stand up a new agent NHI from a freshly-provisioned
workload, no prior credential.

| Step | Caller | Wire call | Output |
|---|---|---|---|
| 1 | operator (via mesh) | `POST /agents/spiffe%3A%2F%2Fexample%2Fagent%2Fnew/tokens`<br/>headers: `X-Caller-Realm: Operator`, `X-Caller-Id: ops:alice` | agent JWT (TTL 300 s) |
| 2 | workload | use the JWT as the workload's identity for the next 5 minutes; re-mint before expiry | renewed JWT |

The workload now has an agent token signed by AIM, with
`sub: spiffe://example/agent/new`. Downstream resolvers verify via
AIM's JWKS. There is no chained subject yet — this is a "raw" agent
identity, no acting-on-behalf.

In production, the operator step is gated by an `Attestor`
implementation: v0.1.x uses `StubAttestor` (accepts any
operator-realm caller); a later release swaps in real hardware /
WebAuthn attestation.

### Scenario B — Agent acting on behalf of a customer

**Goal:** a customer has consented to an agent doing work on their
behalf for the next short window.

Prerequisites:

- Peer customer IdP configured in `AIM_TRUSTED_ISSUERS`.
- SpiceDB schema deployed with `twn/customer:cust-42 may_act_by
  twn/agent:agent-svc-7` written.

| Step | Caller | Wire call | Output |
|---|---|---|---|
| 1 | agent-svc-7 | call peer IdP (out of band; perhaps an OAuth consent flow), receive a customer JWT with `sub: customer:42` | customer JWT |
| 2 | agent-svc-7 | mint its own agent token (Scenario A or a long-lived attestation, depending on deploy) | agent JWT |
| 3 | agent-svc-7 | `POST /oauth/token`<br/>`grant_type=urn:ietf:params:oauth:grant-type:token-exchange`<br/>`subject_token=<customer JWT>`<br/>`subject_token_type=urn:…:jwt`<br/>`actor_token=<agent JWT>`<br/>`actor_token_type=urn:…:jwt`<br/>`audience=https://mcp.example`<br/>`Idempotency-Key: op-123` | composite JWT |

The composite token has:

- `sub: customer:42` (top-level subject preserved per §4.1.6)
- `iss: https://aim.example`
- `aud: ["https://mcp.example"]`
- `act: { sub: "spiffe://example/agent/agent-svc-7", iss: "https://aim.example" }`

The MCP server sees "customer 42 is the principal, being acted-for
by agent-svc-7."

If SpiceDB doesn't have the `may_act_by` row, step 3 returns 400
`invalid_grant`. That's the deny path — feature, not bug.

### Scenario C — Operator-initiated agent invocation (workforce path)

**Goal:** a human operator triggers an agent to do work on internal
systems.

Prerequisites:

- Peer workforce IdP configured in `AIM_TRUSTED_ISSUERS`.
- SpiceDB has `twn/operator:ops:alice may_act_by twn/agent:internal-bot-3`.

| Step | Caller | Wire call | Output |
|---|---|---|---|
| 1 | operator (via workforce IdP SSO) | obtain operator JWT with `sub: operator:ops:alice` | operator JWT |
| 2 | internal-bot-3 | obtain its agent JWT (Scenario A) | agent JWT |
| 3 | internal-bot-3 | `POST /oauth/token` with operator JWT as subject + agent JWT as actor, `audience=https://internal-admin.example` | composite JWT |

The composite token's `sub` is `operator:ops:alice`; the gateway in
front of `internal-admin.example` reads the chain and enforces ACL
as "operator ops:alice is the principal, being acted-for by
internal-bot-3."

This is also the pattern for **operator-attested agent
provisioning**: the operator's JWT proves they approved this
particular agent for this particular use case, all the way down the
audit trail.

### Scenario D — Multi-hop agent delegation

**Goal:** agent A calls a tool that requires acting as agent B,
which in turn calls a downstream MCP server.

Prerequisites:

- `twn/agent:agent-A may_act twn/agent:agent-B` written (the chain-
  delegation relation; rarely used).

| Step | Caller | Wire call | Output |
|---|---|---|---|
| 1 | agent-A | obtain its own agent JWT | A-JWT |
| 2 | agent-A | mint a chained agent JWT — `POST /oauth/token`<br/>`subject_token=<A-JWT>`<br/>`actor_token=<B's agent JWT>`<br/>`audience=https://tool.example` | composite "A-being-acted-by-B" JWT |

The composite token reads as `sub: spiffe://…/agent/agent-A`, `act:
{ sub: spiffe://…/agent/agent-B }`. The depth cap (default 3) limits
how deep this can go.

This pattern is the one that motivates the SpiceDB `twn/agent ->
may_act -> twn/agent` self-relation in §3 of `SPICEDB-SCHEMA.md`. In
practice, most agent platforms don't need it — most agents act for
*humans*, not for other agents — but it's there when the platform
shape demands it (AutoGPT-style hierarchical agent stacks, e.g.).

### Scenario E — Token-introspection at the gateway

**Goal:** a gateway that doesn't link the `jsonwebtoken` Rust crate
wants to verify a token by calling AIM.

AIM exposes `POST /verify` as a convenience:

```
POST /verify
Content-Type: application/json

{ "token": "eyJ…", "expected_audience": "https://mcp.example" }
```

Response shape (HTTP 200 in both branches, RFC 7662 introspection
convention):

```jsonc
// Valid token
{
    "valid": true,
    "principal": {
        "id":     "customer:42",
        "realm":  "Customer",
        "delegation_chain": [
            {"principal_id": "customer:42", "realm": "Customer", "issued_at_unix": …},
            {"principal_id": "spiffe://…/agent/agent-svc-7", "realm": "Agent", "issued_at_unix": …}
        ],
        "scopes": ["hosting.read"]
    }
}

// Invalid token (still HTTP 200; check `valid` first)
{
    "valid": false,
    "error": "audience_mismatch",
    "error_description": "token aud does not match expected_audience"
}
```

Use this only when JWKS-side verification isn't practical — it adds
a network hop on every request and makes AIM a hot path for the
gateway. Prefer JWKS verification with a small in-process cache.

---

## 6 · Integration with common adjacent tools

What AIM expects from each of these and what they need from AIM.
Vendor-neutral; pick the product that fits your platform.

### 6.1 · Generic OIDC IdPs (customer / operator realm)

**Contract:** OIDC discovery doc at `/.well-known/openid-configuration`,
JWKS at the `jwks_uri` (or a stable URL you pin). ES256 / RS256 /
EdDSA signing. Stable `sub` and non-empty `aud`.

**Setup:**

1. Extract a public key from the IdP's JWKS to a PEM file, deploy
   alongside `aim-server`.
2. Append to `AIM_TRUSTED_ISSUERS`.
3. Restart `aim-server`.

**Rotation:** When the IdP rotates its key, repeat step 1 with the
new active key. AIM's Phase 5b will replace this with dynamic JWKS
fetch + cache.

### 6.2 · API gateways / reverse proxies

**Contract:** TLS termination + the `X-Forwarded-For` header for
rate-limit bucketing.

**Setup:** route `/oauth/token`, `/.well-known/*`, `/healthz`,
`/verify` to public. Block `/admin/*` and `/agents/*` from the
public listener; they reach AIM only over the internal mesh.

### 6.3 · Postgres

**Contract:** PostgreSQL 14+. Tables managed by AIM itself via the
embedded migration in `crates/aim-broker/migrations/`.

**Setup:** point `AIM_DATABASE_URL` at a primary; the bundled
sweeper task removes expired idempotency rows every 10 minutes.

### 6.4 · SpiceDB

**Contract:** SpiceDB 1.30+ with the schema from
`docs/SPICEDB-SCHEMA.md` deployed.

**Setup:** `AIM_SPICEDB_ENDPOINT` + `AIM_SPICEDB_PSK`, built with
`--features spicedb`. A failed connect at startup is fatal.

### 6.5 · OpenTelemetry

**Contract:** OTLP/gRPC export over an env-configured endpoint.

**Setup:** standard `OTEL_EXPORTER_OTLP_ENDPOINT` env vars; AIM uses
`tracing` + `tracing-opentelemetry` under the hood. Spans:
`oauth.token`, `agents.tokens.mint`, `verify`, `spicedb.may_act_as`.

### 6.6 · MCP servers

**Contract:** Any MCP server that accepts a bearer JWT or trusts the
gateway sitting in front of it. AIM emits standard RFC 8693
composite tokens; nothing MCP-specific.

**Setup:** the gateway in front of the MCP server verifies the JWT
via AIM's JWKS (or `/verify`), extracts the principal + the `act`
chain, and either forwards an introspected payload to the MCP server
or attaches the JWT as-is. Set `aud` to the MCP server's URL via the
`audience` parameter at exchange time.

### 6.7 · Hashicorp Vault (or equivalent secrets manager)

**Contract:** AIM is a *consumer* of signing keys; the secrets
manager *delivers* them.

**Setup:** mount the active signing key into the AIM container as a
file at `AIM_KEY_STORE_PATH/<id>.active.pem`. Use whichever sidecar
(Vault agent, External Secrets Operator, AWS Secrets Manager CSI
driver) your platform prefers. AIM doesn't talk to the secrets
manager directly; that's the platform's job.

### 6.8 · AI agent frameworks (LangGraph, LlamaIndex, custom)

**Contract:** the framework owns the agent loop; AIM owns the
identity. When the agent needs to call an external tool with
delegated authority:

1. The framework holds an agent JWT (from Scenario A).
2. When tool invocation requires acting on behalf of a customer or
   operator, the framework calls `POST /oauth/token` with the
   appropriate subject token (acquired separately) and the agent's
   JWT as actor.
3. The framework attaches the resulting composite JWT to the tool
   call.

The `aim-client` crate gives you a typed wrapper for step 2:

```rust
let exchanged = client
    .exchange()
    .subject_token(&customer_jwt)
    .actor_token(&agent_jwt)
    .audience("https://mcp-tool.example")
    .idempotency_key(&format!("agent-task-{task_id}"))
    .send()
    .await?;
```

Use the `task_id` (or any other deterministic per-request id) as the
`Idempotency-Key` so retries are idempotent. If your framework
retries on transient errors, this prevents minting duplicate tokens.

---

## 7 · Anti-patterns

Patterns to avoid, paired with the right alternative.

| Don't | Do | Why |
|---|---|---|
| Self-assert the realm in the JWT (`{"realm": "Customer"}`) | Let AIM derive realm from `iss` | The realm is policy, not data. Self-asserted realm is unverifiable. |
| Embed the JWT in a URL query string | `Authorization: Bearer` header | Query-string tokens leak into proxy logs, browser history, referrer headers. |
| Cache JWKS for hours | Cache for 5–10 minutes (match AIM's `cache-control: max-age=600`) | Key rotation needs to propagate. |
| Long-lived agent JWTs (hours) | Short TTL (≤ 300 s) + re-mint loop | The whole point of NHI tokens is short-lived blast radius. |
| Run AIM with `--no-default-features` in prod | `--features postgres,webui,spicedb` | Default-features gives you in-memory idempotency (no multi-replica) and `AllowAllMayActChecker` (not enforcing). |
| Expose `/admin/*` to the public internet | Block at the edge; gate behind mesh + injected headers | The header-based auth carries no authority on a public network. |
| Use `Idempotency-Key` collision-resistant across requests but not across retries | Use a deterministic key per logical operation | Retries must produce the same key or you double-mint. |
| Hardcode peer-IdP URLs in code | Configure via `AIM_TRUSTED_ISSUERS` | Vendor neutrality + env-rotation. |
| Treat `temporarily_unavailable` from `/oauth/token` as `invalid_grant` | Retry with backoff; never silently fall back to a less-privileged path | The two errors are deliberately distinct: "we can't right now" vs "you can't ever." |

---

## 8 · Observability checklist

What to watch in production. Names are span names + metric names AIM
emits.

| Signal | What's healthy | What's a smell |
|---|---|---|
| `oauth.token` p99 latency | < 100 ms | > 250 ms — likely SpiceDB slow path or Postgres contention |
| `oauth.token` error rate by code | `invalid_grant` flat, `temporarily_unavailable` ≈ 0 | Sustained `temporarily_unavailable` = SpiceDB or Postgres unhealthy |
| `agents.tokens.mint` rate | matches your agent provisioning cadence | Spikes uncorrelated to deploys = possible mesh-edge breach (somebody is reaching `/agents/*` who shouldn't) |
| `verify` 429s | 0 | Means someone's hammering `POST /verify` instead of caching JWKS |
| `key_store.active_kid` change events | one per rotation window | Multiple per minute = rotation thrash |
| SpiceDB `CheckPermission` p99 | < 20 ms (single-region) | > 100 ms = schema or relationship cardinality problem |

---

## 9 · Reading list

- `docs/ARCHITECTURE.md` — crate layout, request flow.
- `docs/SPICEDB-SCHEMA.md` — `.zed` format + the `twn-aim` schema.
- `docs/ROADMAP.md` — what's done, what's deferred.
- RFC 8693 — token exchange.
- RFC 7519 — JWT.
- RFC 7517 — JWKS.
- RFC 7638 — JWK thumbprint (the `kid` derivation AIM uses).
- IETF [WIMSE WG](https://datatracker.ietf.org/wg/wimse/) drafts —
  workload identity in multi-system environments.
- [SPIFFE](https://spiffe.io/docs/latest/spiffe-about/overview/) —
  the URI / SVID model AIM's `sub` follows.
- [SpiceDB
  Concepts](https://authzed.com/docs/spicedb/concepts/relationships)
  — the relationship model.

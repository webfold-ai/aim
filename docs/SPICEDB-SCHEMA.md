# SpiceDB Schema (`.zed`) — Format, AIM's Schema, and Operational Workflow

This is the operator guide for the [SpiceDB](https://authzed.com/)
authorization graph that backs AIM's RFC 8693 §`may_act` check. It
covers the `.zed` schema language end-to-end, the canonical `twn-aim`
schema AIM expects to find deployed, how to modify it safely, how to
roll changes out across environments, and how to test schema changes
before they reach prod.

If you only want to deploy the canonical schema and move on, skip to
[§ The canonical `twn-aim` schema](#the-canonical-twn-aim-schema) and
[§ Deploying / updating the schema](#deploying--updating-the-schema).
The earlier sections explain *why* the schema looks the way it does.

> SpiceDB is not bundled in AIM. AIM speaks to it over gRPC via the
> `authzed-rs` client (behind the `spicedb` feature). You run SpiceDB
> yourself — a single Postgres-backed instance for dev, a CockroachDB
> cluster for multi-region prod, or [Authzed
> Dedicated](https://authzed.com/dedicated) as a managed option. AIM
> cares about three things: the gRPC endpoint, the preshared key, and
> the schema being the one it expects.

---

## 1 · `.zed` in 60 seconds

The `.zed` format is the SpiceDB Schema Language: a typed declaration
of the **object types** in your authorization graph, the **relations**
that connect them, and the **permissions** computed from those
relations. It compiles to a `WriteSchemaRequest` you push over gRPC
(or paste into the Authzed playground).

A minimal schema:

```zed
definition user {}

definition document {
    relation viewer: user
    relation editor: user

    permission view = viewer + editor
    permission edit = editor
}
```

Reading top-to-bottom:

- `definition` introduces an **object type** — `user`, `document`. An
  object's identity at runtime is `<type>:<id>` (e.g. `user:alice`,
  `document:42`).
- `relation` declares an edge: a `viewer` on a `document` is a
  `user`. You write these edges at runtime with `WriteRelationships`
  calls (one row per edge).
- `permission` declares a **computed view** over relations. It does
  **not** add to the graph — it's a rule for answering
  `CheckPermission` queries.
- `+` is set union. The expression language also supports `&`
  (intersect), `-` (exclude), and `->` (arrow / walk a relation).

That's the entire language at the surface. The full toolbox sits on
top of these primitives.

### 1.1 · Permission expression toolbox

| Operator | Reads as | Example | Notes |
|---|---|---|---|
| `+` | "OR" | `viewer + editor` | Either relation grants the permission. |
| `&` | "AND" | `viewer & paying` | Both relations must hold. Rarely used outside of multi-tenancy gates. |
| `-` | "minus / exclude" | `viewer - banned` | Subtracts; useful for revocations on top of a broad grant. |
| `->` | "walk" / arrow | `parent->view` | Resolves through a relation: "anyone who has `view` on the parent." |
| `nil` | empty set | n/a | Used to mean "no implicit grant"; sometimes seen in caveat-only permissions. |
| `( … )` | grouping | `(a + b) - c` | Standard precedence overrides. |
| `with <caveat>` | conditional | `viewer with after_hours` | Attaches a caveat (see §1.3). |

### 1.2 · Relation type expressions

A relation's right-hand side is a **type expression** describing what
kinds of subjects can sit at that edge. The most common shapes:

```zed
relation member: user                          # any user
relation reader: user | group#member           # union of types (incl. subject relation)
relation owner:  user:*                        # wildcard — any user
relation parent: folder | organization         # heterogeneous parent
```

The `#` notation in `group#member` is a **subject relation**: "the
`member` relation on a `group`." That's how groups get expanded
transparently — when you grant `reader = group#member` to a doc, any
user `WriteRelationships`'d into the group's `member` relation
inherits the grant.

The `user:*` wildcard is a public-grant escape hatch — read it as
"any object of type `user`, including ones we don't know yet." Use
sparingly; SpiceDB lets you check whether a permission is held by
wildcard separately from a specific user, so unintended public grants
are visible at audit time.

### 1.3 · Caveats — conditional permissions

A **caveat** is a parameterised predicate. You declare it once and
attach it at the relation row.

```zed
caveat ip_in_cidr(client_ip ipaddress, allowed_range string) {
    client_ip.in_cidr(allowed_range)
}

definition document {
    relation viewer: user with ip_in_cidr
    permission view = viewer
}
```

At runtime you write the relation row with caveat context:

```
document:42 viewer user:alice [ip_in_cidr:{"allowed_range":"10.0.0.0/8"}]
```

And you pass the caveat context to `CheckPermission`:

```
CheckPermission(
    resource = document:42,
    permission = "view",
    subject = user:alice,
    context = { "client_ip": "10.0.0.42" }
)
```

The check returns `CONDITIONAL` if the context is missing, `HAS` if
the predicate is satisfied, `NOT_HAS` otherwise. AIM does **not**
currently use caveats in the `may_act_as` path — every check is
unconditional — but the operator console's "schema preview" surface
will accept caveats once iter-18 lands.

### 1.4 · Reserved words and naming

- Object type and relation names are lowercase `[a-z_][a-z0-9_]*`.
- The `/` in `twn/agent` is a **namespace prefix** — it scopes the
  type to a logical schema "module." Use it for multi-tenant slicing
  or to keep related types together; it does not change semantics.
- `definition`, `relation`, `permission`, `caveat`, `nil` and the
  expression operators are reserved.

For the full grammar, see the upstream
[SpiceDB Schema Language docs](https://authzed.com/docs/spicedb/concepts/schema).

---

## 2 · AIM's `may_act_as` model in three sentences

RFC 8693 §`may_act` answers: "may this actor token act on behalf of
this subject?" AIM delegates that question to SpiceDB with one call:

```
CheckPermission(
    resource   = twn/<subject-realm>:<subject-id>,
    permission = "may_act_as",
    subject    = twn/agent:<actor-id>
)
```

A `TRUE` from SpiceDB means the broker mints the composite token; a
`FALSE` means `invalid_grant`; a transport or schema error means
`temporarily_unavailable` (fail loud, not fail open — see
`crates/aim-broker/src/mayact.rs`). Everything else in this document
is about how to design, write, deploy, and evolve the schema that
makes the right answer come back.

---

## 3 · The canonical `twn-aim` schema

This is the baseline AIM expects. Save it as
`infrastructure/recipes/spicedb/twn-aim-schema.zed` and deploy via
`zed schema write` (see §6).

```zed
// twn-aim — SpiceDB schema for AIM's RFC 8693 `may_act_as` enforcement.
//
// Object types are namespaced under `twn/` so this schema can coexist
// with unrelated authorization graphs in the same SpiceDB instance.
//
// Compatible with: AIM v0.1.x (SpiceDB ≥ 1.30.0 for the writeRelationship
// expiry API used by short-lived grants).

// ─────────────────────────── core subjects ────────────────────────

definition twn/agent {
    // Operator-controlled allowlist of agents that may act on behalf
    // of this agent itself (chained-actor flows). Rarely used —
    // direct agent→agent delegation is the exception, not the rule.
    relation may_act:    twn/agent
}

definition twn/customer {
    // Agents granted may_act_as on this customer. The `relation` is
    // written by an upstream consent flow (out of band — AIM does not
    // mutate this graph).
    relation may_act_by: twn/agent

    permission may_act_as = may_act_by
}

definition twn/operator {
    // Same shape as twn/customer; separated by type so policy can
    // diverge along realm lines (operators can be revoked via the
    // workforce IdP independent of any customer-side flow).
    relation may_act_by: twn/agent

    permission may_act_as = may_act_by
}

// ─────────────────────────── chained acting ───────────────────────

// twn/agent is also a valid `resource` for may_act_as so an actor can
// act on behalf of *another* agent. The relation lives on twn/agent
// itself (above); the permission is a separate definition because
// permissions can't reference the type they're defined on without a
// relation already declared.
extend definition twn/agent {
    permission may_act_as = may_act
}

// ─────────────────────────── resources (optional) ─────────────────

// twn/resource exists so policies can be authored at the level of a
// downstream MCP upstream — e.g., "agent X may_act_as customer Y *for
// resource R*." AIM's current may_act check does NOT take a resource
// parameter (one knob = one check); this type is reserved for the
// future iter that adds resource-scoped grants.

definition twn/resource {
    relation owner_customer: twn/customer
    relation owner_operator: twn/operator

    // Walk-through: the resource's owner's may_act_by relation also
    // grants act-on-behalf at the resource level.
    permission may_act_as =
        owner_customer->may_act_as +
        owner_operator->may_act_as
}
```

A few design choices worth calling out:

- **Permissions, not relations, are what AIM checks.** AIM calls
  `CheckPermission`, never `LookupSubjects`. That means you can
  freely refactor the *internal* relations without changing the
  query shape AIM sends — as long as the permission name
  `may_act_as` keeps pointing somewhere sensible on every resource
  type AIM might check.
- **No wildcards.** `user:*`-style grants would be a footgun in a
  workforce-delegation graph. If you genuinely need "any agent may
  act as customer X," prefer adding an `internal_service` agent and
  granting that one identity, then auditing its issuance.
- **No caveats yet.** Time-of-day, IP, and request-tag caveats are
  obvious next steps but are deferred to iter-18.
- **`twn/resource` is reserved.** The check AIM does today is
  resource-blind. The type is in the schema so introducing
  resource-scoped grants later doesn't force a backfill.

---

## 4 · Modifying the schema

Pick one of three shapes, in increasing order of operational risk:

### 4.1 · **Add a new object type** — low risk

Adding `definition twn/new_thing { … }` is purely additive. No
existing `CheckPermission` calls will start returning a different
answer because no one was asking about the new type. Deploy via §6,
no migration needed.

### 4.2 · **Add a new relation or permission on an existing type** — low-to-medium risk

Adding `relation extra: …` or `permission new_perm = …` is also
additive. The risk is that someone reading the schema later
misinterprets which permission AIM actually checks. Mitigations:

- Keep the `may_act_as` permission name reserved for AIM. Use any
  other name (e.g. `may_view`) for adjacent use cases.
- Comment heavily — `// AIM checks: may_act_as` at the top of every
  type AIM might query.

### 4.3 · **Rename a relation, change a permission's expression, or change a type's namespace** — high risk

These are breaking changes from SpiceDB's perspective: existing
relationship rows continue to exist, but they may stop satisfying the
permission they used to. Two safe patterns:

1. **Expand-and-contract.** Add the new shape alongside the old.
   Backfill any required relationship rows. Flip AIM's check (no
   change in AIM — `may_act_as` is the only permission name it
   queries, so this only applies if you rename it, which you
   shouldn't). Wait one rotation window. Remove the old shape.
2. **Schema versioning via namespace.** Move the new type to
   `twn/v2/agent` etc., write a parallel set of relationships, and
   migrate consumers one at a time. AIM would need an env knob to
   point at the new namespace; this is more work but isolates blast
   radius.

> **A schema change always lands together with the relationship
> writes that make it correct.** If you add a new relation that AIM's
> check now requires, but no row populates it, every previously
> successful `may_act_as` check returns `FALSE` and `invalid_grant`
> bubbles up to every downstream caller. Treat schema + initial
> relationships as a single migration unit.

---

## 5 · Schema management workflow

### 5.1 · Source of truth

`infrastructure/recipes/spicedb/twn-aim-schema.zed` is the canonical
file. Treat it like a database migration script:

- **Version-controlled** in git, alongside the consumer (AIM) it
  serves.
- **Reviewed** like code — schema changes are PRs, not one-off `zed`
  commands.
- **Tested** via the `zed validate` lint + an integration test that
  brings up a fresh SpiceDB container, applies the schema, writes a
  minimal relationship set, and runs the same `CheckPermission`
  queries AIM does.

### 5.2 · Environment promotion

| Environment | SpiceDB instance | Schema source | Who writes it |
|---|---|---|---|
| `local-dev` | docker-compose'd `spicedb serve --grpc-preshared-key dev` | `.zed` file from a developer's checkout | the developer, via `zed schema write` |
| `staging` | shared SpiceDB cluster | `main` branch of the consumer repo | CI on merge to `main` |
| `prod` | hardened SpiceDB cluster (CockroachDB-backed) | tagged release | release pipeline on `v*` tag |

The staging→prod gap is the integration-test surface — every change
exercised in staging for at least one release cycle before promotion.

### 5.3 · Concurrent writers

SpiceDB serialises schema writes; concurrent `zed schema write` calls
race-resolve as last-write-wins. If you have multiple consumer repos
sharing a SpiceDB instance, **pick one as the schema owner** and
have the others read-only — preferably a meta-repo that aggregates
the schemas of all consumers. Two repos pushing conflicting schemas
to the same instance is an outage waiting to happen.

---

## 6 · Deploying / updating the schema

### 6.1 · Prerequisites

- A running SpiceDB instance, reachable over gRPC.
- The preshared key (the `--grpc-preshared-key` SpiceDB was started
  with).
- The [`zed`
  CLI](https://github.com/authzed/zed) installed locally or in your
  release runner.

Set up an alias:

```bash
zed context set staging spicedb.staging.example:50051 'PRESHARED-KEY' --insecure=false
zed context use staging
```

### 6.2 · Dry-run / preview

`zed` doesn't have a built-in `--diff` against a deployed schema, but
you can read the current schema:

```bash
zed schema read > /tmp/current.zed
diff -u /tmp/current.zed infrastructure/recipes/spicedb/twn-aim-schema.zed
```

If the diff is empty, no write is needed.

### 6.3 · Validate

`zed validate` catches syntax errors and type-expression mistakes
without contacting a SpiceDB:

```bash
zed validate infrastructure/recipes/spicedb/twn-aim-schema.zed
```

### 6.4 · Write

```bash
zed schema write infrastructure/recipes/spicedb/twn-aim-schema.zed
```

SpiceDB returns a `WrittenAt` ZedToken — record it in the deploy log,
useful for the post-deploy verification step below. The write is
atomic per `WriteSchemaRequest`; either every definition lands or
none do.

### 6.5 · Backfill relationships (if the schema added a required edge)

```bash
zed relationship create twn/customer:cust-123 may_act_by twn/agent:agent-svc-7
```

For bulk loads, generate a NDJSON file and pipe it in:

```bash
cat backfill.ndjson | zed relationship bulk
```

### 6.6 · Verify

Run the same check AIM will run, against a representative
relationship:

```bash
zed permission check twn/customer:cust-123 may_act_as twn/agent:agent-svc-7
# => true
```

If you have a CI bot account, automate this: every deploy fires off
N representative `permission check` queries and asserts the expected
result.

### 6.7 · Roll back

SpiceDB doesn't support schema rollback as a first-class operation —
your rollback path is **`zed schema write` of the previous file**.
This is why the `.zed` file lives in git: `git checkout <prev-tag> --
infrastructure/recipes/spicedb/twn-aim-schema.zed` then
`zed schema write` is your rollback.

If you've added relationship rows in the forward direction that the
rollback schema can't accommodate (e.g. you added a new relation,
backfilled rows into it, then rolled back the schema), SpiceDB will
reject the schema write: it refuses to drop a type or relation while
relationship rows still reference it. You'll need to delete the
relationships first:

```bash
zed relationship bulk-delete --resource-type twn/customer --relation may_act_by
```

Plan for this — design changes to be **reversible at the
relationship level** before merging.

---

## 7 · Testing schema changes

Three layers, cheapest to most expensive:

### 7.1 · `zed validate` — pre-commit

Syntax + type errors. Wire into `.git/hooks/pre-commit` or a CI lint
job.

### 7.2 · Local SpiceDB container — pre-merge

Spin up SpiceDB in a docker container, apply the schema, run a
fixture set of `WriteRelationships` and `CheckPermission` calls.

```bash
docker run --rm -d --name sdb-test \
  -p 50051:50051 \
  authzed/spicedb:latest serve --grpc-preshared-key test
zed context set test localhost:50051 test --insecure
zed schema write infrastructure/recipes/spicedb/twn-aim-schema.zed
zed relationship create twn/customer:c1 may_act_by twn/agent:a1
zed permission check twn/customer:c1 may_act_as twn/agent:a1
docker rm -f sdb-test
```

The AIM `aim-broker` test rig (under `crates/aim-broker/src/mayact.rs`,
behind `--features spicedb`) does this end-to-end against a
`testcontainers`-managed SpiceDB. Use that as the template for any
new schema-edge test.

### 7.3 · Staging soak — pre-prod

A staging SpiceDB running the candidate schema for at least one
release cycle, with synthetic traffic shaped like prod. The
acceptance criterion is **zero unexpected `temporarily_unavailable`
events** in the AIM logs: that's the signal that the schema query
plan and the AIM client are aligned.

---

## 8 · Multi-tenancy patterns

For a single-tenant deploy, the schema in §3 is enough. For
multi-tenant, two viable shapes:

### 8.1 · Tenant prefix in the object id

```
twn/customer:tenantA__cust-123
twn/agent:tenantA__agent-svc-7
```

Cheap and zero schema change. Risk: a typo in any consumer's
prefix-building code crosses the tenant boundary. Mitigations:
encapsulate the prefix building in a single library, and never accept
a raw id from a tenant boundary without re-prefixing.

### 8.2 · Tenant namespace in the schema

```zed
definition twn/tenant {
    relation customer: twn/customer
    relation agent:    twn/agent
}

extend definition twn/customer {
    relation tenant: twn/tenant
}
```

Stronger isolation; the SpiceDB graph itself enforces that an agent
in tenant A can't reach a customer in tenant B even if a relationship
row is accidentally written. Cost: every `CheckPermission` is one
hop deeper.

For AIM's v0.1.x, the prefix-in-id shape is the recommended starting
point. The tenant-namespace shape lands with the iter-15c work
referenced in `ROADMAP.md`.

---

## 9 · Common pitfalls

| Symptom | Diagnosis | Fix |
|---|---|---|
| Every `may_act_as` check returns `FALSE` after deploy | Schema added a new required relation; no relationships written | Backfill rows (§6.5). Until you do, AIM returns `invalid_grant` for every exchange. |
| `CheckPermission` returns `CONDITIONAL` | A caveat was added but the AIM call sends no context | AIM v0.1.x doesn't send caveat context. Drop the caveat or wait for iter-18. |
| `temporarily_unavailable` after a schema write | AIM cached the old schema's query plan; broker logs show "expected relation X" mismatch | Restart `aim-server` or wait for the schema-watch reconnect (≈ 30s). The schema's API version is the gate. |
| `zed schema write` says "cannot drop relation X while relationships exist" | You tried a destructive schema change without first deleting rows | `zed relationship bulk-delete --resource-type … --relation …` then retry. |
| Tests pass locally, fail in staging | Local SpiceDB is in-memory; staging is Postgres or CockroachDB. Some plans only show up under the persistent driver | Run the integration test against the staging driver in CI. |

---

## 10 · References

- [SpiceDB Schema Language](https://authzed.com/docs/spicedb/concepts/schema)
- [Zanzibar paper (Google,
  2019)](https://research.google/pubs/zanzibar-googles-consistent-global-authorization-system/)
  — the underlying model SpiceDB implements.
- RFC 8693 §4.4 — `may_act` claim. AIM's `mayact` module:
  `crates/aim-broker/src/mayact.rs`.
- ferrousgate iter-13b:
  `sanguinehost/ferrousgate/docs/specs/iter-13b-spicedb-agent-schema.md`
  — the design rationale for the `twn/*` namespace and the realm
  taxonomy.
- The `zed` CLI: <https://github.com/authzed/zed>.

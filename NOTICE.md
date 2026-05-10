# NOTICE

AIM is a hard fork. This file documents attribution and license
compliance.

---

## Upstream: Zeroid (`highflame-ai/zeroid`)

- **Project**: Zeroid
- **Source**: https://github.com/highflame-ai/zeroid
- **License**: Apache-2.0
- **Language**: Go (upstream is a Go service)
- **Purpose**: Reference implementation of agent identity tokens with
  SPIFFE URI subjects and RFC 8693-style `act` chains. Cited as
  the design source in ferrousgate's iter-17a research doc.

The upstream is in Go; AIM is in Rust. This is a **semantic hard
fork** — we port the design (HTTP routes, JWT shape, domain types,
config knobs, the `act`-chain semantics) to Rust as
AIM-original code in `crates/aim-*`. We do NOT cross-compile or
shell out to the upstream binary.

The Go source lives at `upstream/zeroid/` as a `git subtree` for
reference + diff use only. It is excluded from the Cargo workspace
(`workspace.exclude = ["upstream/zeroid"]`) and is not built or
tested as part of AIM.

AIM derives the following design surfaces from Zeroid:

- ES256 JWT issuance for agent identities
- SPIFFE URI subject format
- `act`-chain encoding per RFC 8693 §4.1.5 (nested objects, outermost
  = current actor)
- `delegation_depth` policy counter
- JWKS serving + key-rotation flow
- Hook lifecycle (post-issuance, post-verification audit hooks)
- `/issue` + `/verify` HTTP route shape
- Configuration model (env-driven, no global mutable state)

When porting a specific surface, the corresponding Rust file carries
a header:

```rust
// Origin: upstream/zeroid/<go-file-path> @ <upstream sha>
// Adapted: <one-line summary of port decisions>
```

The Zeroid upstream history is preserved as the `upstream` remote in
this repository:

```bash
git remote -v   # shows: upstream  https://github.com/highflame-ai/zeroid.git
git fetch upstream main
git log upstream/main --oneline
```

---

## AIM-original surfaces

The following are not derived from upstream:

- **RFC 8693 token-exchange broker**: full grant implementation per
  iter-17a §rec-1 through §rec-10. Mandatory `audience`,
  `Idempotency-Key` requirement, default-deny cross-realm exchange,
  configurable depth cap.
- **Realm-aware exchange policy**: rejects subject/audience pairs
  that cross customer↔operator boundaries unless explicitly
  allow-listed.
- **SpiceDB `may_act` integration**: consumes the canonical TWN
  schema (`twn/customer`, `twn/operator`, `twn/agent`,
  `twn/resource`) defined in ferrousgate iter-13b.

Source files carrying AIM-original implementation are marked with a
`// AIM-original` header at the top.

---

## License compliance

Upstream is Apache-2.0; AIM is Apache-2.0. No license conflicts.

When patches are useful upstream, port only the relevant change
absent of AIM-original additions unless those additions are themselves
intended for upstream contribution.

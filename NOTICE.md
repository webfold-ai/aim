# NOTICE

AIM is a hard fork. This file documents attribution and license
compliance per Apache-2.0 §4.

---

## Upstream: Zeroid (`highflame-ai/zeroid`)

- **Project**: Zeroid
- **Source**: https://github.com/highflame-ai/zeroid
- **License**: Apache-2.0
- **Language**: Go (the upstream is a Go service)
- **Purpose**: Reference implementation of agent identity tokens with
  SPIFFE URI subjects and RFC 8693-style `act` chains. Cited as
  the design source in ferrousgate's iter-17a research doc.

The upstream is in Go; AIM is in Rust. This is a **semantic hard
fork** — we ported the design (HTTP routes, JWT shape, domain types,
config knobs, the `act`-chain semantics) to Rust as AIM-original code
in `crates/aim-*`. We do not cross-compile or shell out to the
upstream binary.

A `git subtree` of the upstream at commit `8843988` was vendored under
`upstream/zeroid/` between 2026-05-09 and 2026-06-16 as a porting
reference. With the Rust port complete (Phases 0–5), the subtree was
removed; the upstream source is reachable via the URL above and the
removal commit's parent in this repository's history retains the
snapshot we ported from.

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
- **Operator console** (`aim-webui`): dashboard, JWT inspector, mint
  / exchange / verify playground, on-disk key rotation, env config
  inspection.
- **Rust HTTP SDK** (`aim-client`): typed builders over every route,
  shared `Claims` / `Realm` / `DelegationStep` types with `aim-core`.

Source files carrying AIM-original implementation are marked with a
`// AIM-original` header at the top.

---

## License compliance

Upstream is Apache-2.0; AIM is Apache-2.0. No license conflicts. This
NOTICE preserves attribution per §4(d); the upstream's `LICENSE` and
`NOTICE` files are not required to remain in-tree once the derived
source is removed, but the attribution above is.

When patches are useful upstream, port only the relevant change
absent of AIM-original additions unless those additions are themselves
intended for upstream contribution.

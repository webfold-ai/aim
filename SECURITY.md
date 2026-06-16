# Security Policy

## Supported Versions

AIM is pre-1.0. Only the latest `0.x` release line receives security
fixes. There are no LTS branches.

| Version  | Supported |
|----------|-----------|
| `0.1.x`  | ✅        |
| `< 0.1`  | ❌        |

## Reporting a Vulnerability

Please report security issues **privately** via GitHub's private
vulnerability disclosure:

  https://github.com/sanguinehost/aim/security/advisories/new

If GitHub advisory disclosure is unavailable to you, email
`security@sanguinehost.com` with:

- A description of the vulnerability and its impact
- Steps to reproduce (proof-of-concept, request bodies, JWT shapes,
  etc.)
- Affected version(s) / commit SHA
- Your disclosure timeline preference

We aim to acknowledge within **2 business days** and provide a
mitigation timeline within **7 business days**. AIM follows
coordinated disclosure: please do not publish details before the fix
ships and downstream consumers (`ferrousgate`, deploy environments)
have had a reasonable window to upgrade.

## Scope

In scope:

- The `aim-core`, `aim-issuer`, `aim-broker`, `aim-server`,
  `aim-client` crates and the published Docker image.
- The HTTP surfaces documented in `docs/ARCHITECTURE.md` and the
  RFC 8693 broker behaviour.
- Key custody, JWKS rotation, and the `act`-chain composition logic.

Out of scope:

- Issues in the Go upstream (`highflame-ai/zeroid`) — report those to
  the upstream project. AIM is a Rust reimplementation; the upstream
  source is not vendored in this repository.
- Issues that require a privileged operator-realm caller behaving
  maliciously (operators are inside the trust boundary).
- Theoretical timing attacks below the precision a network adversary
  could observe.

## Supply Chain

- CI runs `cargo-deny` (advisory + license + source check), Semgrep,
  and CodeQL on every PR.
- The OpenSSF Scorecard runs weekly; results are published.
- Release images are signed with Sigstore/cosign (keyless OIDC) and
  shipped with a CycloneDX SBOM as a release artifact.
- All GitHub Actions are pinned to commit SHAs; Dependabot bumps them
  weekly.

## Cryptographic Posture

- All signing is ES256 (P-256 ECDSA); the keystore zeroes key material
  on drop.
- `unsafe_code = "forbid"` workspace-wide.
- TLS uses rustls; no `openssl-sys` is permitted (enforced by
  `deny.toml`).

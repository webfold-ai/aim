# Changelog

All notable changes to this project are documented here. The format is loosely
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); the project
follows [Semantic Versioning](https://semver.org/) once it ships a tagged
release.

## [Unreleased]

### Changed

- **One-pass deterministic detection** (`pii-core::detect`) — the three separate
  detector passes (`regex_pass`, `secrets`, `intl`) are collapsed into a single
  sweep over the text. The pattern-shaped recognizers (email, phone, AU-IDs,
  credentials, ~30 international IDs) are compiled into **one DFA** — a single
  `(state, byte) → state` transition table — so advancing every pattern is one
  array GET per byte rather than a per-pattern matcher run D times; IP/card and a
  few group-repetition shapes are direct byte validators at their trigger bytes;
  the merge resolves overlaps. On a 20 MB mixed corpus this runs at **~189 MB/s vs
  42 MB/s for the previous regex-crate three-pass baseline** (4.5×) — one pass, no
  SIMD, within ~4× of a raw n-gram counter (the GET-speed ceiling).
- **Zero-dependency** — detection no longer depends on the `regex` crate (nor its
  `regex-automata` / `regex-syntax` / `aho-corasick` tree). Pattern shapes run on
  an in-tree regex-syntax engine (`pii-core::tmatch`, a prefiltered membership
  matcher with per-byte dispatch — no backtracking); IPv4/IPv6/card/AU-phone and
  the credential captures are direct byte validators feeding the existing
  checksums. Smaller WASM bundle for the local-first browser/worker builds, one
  fewer dependency to vet.
- **More precise phone detection** — recognizers are now *format-anchored*
  (word-bounded), so a phone- or ID-shaped window *embedded inside a longer digit
  run* is no longer matched. On the test corpus this drops 3,776 false-positive
  `PHONE_NUMBER` spans (all confirmed embedded substrings) while keeping every
  genuine standalone match; the same anchoring keeps SSN-shaped values from being
  mislabelled `AU_TFN`. Every genuine finding the regex-crate baseline produced is
  reproduced span-for-span.

### Added

- `charts/pii-svc/` — Helm chart for a highly-available Kubernetes deployment:
  Gateway API (`HTTPRoute`) exposure, HorizontalPodAutoscaler, PodDisruptionBudget,
  soft pod-anti-affinity, and hardened pod-security defaults (non-root, read-only
  root FS, dropped capabilities). `.github/workflows/helm.yml` lints and renders it.
- International identifier detection (`pii-core::intl`) — ~30 locales, checksum-
  validated where a public algorithm exists (ISO 7064 / Verhoeff / Luhn / mod-11 /
  mod-97), context-gated where none does. IPv6 and US/E.164 phone added to the
  deterministic pass.
- The resonance web (`pii-core::resonance`, opt-in via `PII_RESONANCE`) — the
  prose-membership detector; see [`docs/RESONANCE.md`](docs/RESONANCE.md).
- `crates/pii-client` — async Rust SDK for the `/redact` HTTP API. Shares the
  wire types with `pii-core` so callers get the same `Finding` /
  `RedactResponse` shape the server emits.
- `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, `CODE_OF_CONDUCT.md`.
- `openapi.yaml` — OpenAPI 3.1 spec for the `/healthz` and `/redact` endpoints.
- `.github/workflows/codeql.yml` — CodeQL static analysis (Rust + Actions).
- `.github/workflows/semgrep.yml` — Semgrep SAST with the Rust + secrets rule
  packs.
- `.github/workflows/release.yml` — tagged-release pipeline: multi-arch Docker
  image to GHCR, SBOM, cosign keyless signature, and `pii-client` publish to
  crates.io.
- `.github/workflows/scan.yml` — Trivy image scan + `pii-svc scan` self-check on
  the working tree.
- `.github/dependabot.yml` — weekly updates for Cargo, Docker, and GitHub
  Actions.
- Issue and pull-request templates.
- Tightened `deny.toml` — RustSec vulnerability and unmaintained crates are now
  denied (previously only yanked crates were).

### Changed

- README rewritten as a standalone introduction. The pademelon integration is
  now one section under "Integrations" rather than the framing of the whole
  project.
- README and `openapi.yaml` updated to document the international-ID coverage
  (`pii-core::intl`) and the Kubernetes / Helm deployment path.

## [0.1.0] — unreleased

Initial code — not yet tagged. See `git log` for the development history.

# Changelog

All notable changes to this project are documented here. The format is loosely
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); the project
follows [Semantic Versioning](https://semver.org/) once it ships a tagged
release.

## [Unreleased]

### Changed

- **Zero-dependency detection** — the deterministic detectors (`regex_pass`,
  `secrets`, `intl`, `identity`) no longer depend on the `regex` crate (nor its
  `regex-automata` / `regex-syntax` / `aho-corasick` tree). Provider-key and
  international-ID *shapes* run on an in-tree regex-syntax engine
  (`pii-core::tmatch`, a prefiltered membership matcher — no backtracking);
  IPv4/IPv6/phone/card and the credential captures are direct byte validators
  feeding the existing checksums. Detection behaviour is unchanged (all tests
  pass); the payoff is a smaller WASM bundle for the local-first browser/worker
  builds and one fewer dependency to vet.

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

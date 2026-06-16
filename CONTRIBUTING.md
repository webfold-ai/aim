# Contributing to pii-svc

Thanks for considering a contribution. This project is a sovereign-Rust PII
detection / redaction service: it processes sensitive text, so changes need to
clear a higher correctness bar than a typical web service.

## Ground rules

- **Apache-2.0 inbound = outbound.** Everything you contribute is licensed under
  Apache-2.0 (see `LICENSE`). By opening a PR you confirm you have the right to
  contribute the change under that licence.
- **Permissive deps only.** No GPL / AGPL / BUSL / SSPL / Elastic / Commons
  Clause. `cargo-deny` enforces this in CI (`deny.toml`).
- **No `unsafe`, no `unwrap`, no panics.** Workspace lints (`unsafe_code = deny`,
  `clippy::unwrap_used = deny`, `clippy::panic = deny`) make these hard errors.
  Use `?` + `anyhow::Context` for fallible call sites.
- **Detection correctness is verified by tests.** New detectors (regex, checksum,
  NER label) must come with positive *and* negative cases. Checksums need at
  least one canonical test vector from the issuing authority's docs where one
  exists (TFN/ABN/Medicare/Luhn already follow this pattern).

## Dev loop

```bash
# unit + integration tests across the workspace
cargo test --workspace --all-features

# lints — must be clean (CI runs with -D warnings)
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings

# licence / advisory gate
cargo deny check

# regex/checksum-only build (no ONNX, no model download — fast path for hacking)
cargo run -p pii-svc --no-default-features

# full build (downloads the GLiNER-PII model on first run)
cargo run -p pii-svc
```

## Branching & commits

- Cut feature branches off `main`; PRs target `main`.
- One logical change per PR. If you're touching detection logic *and* the HTTP
  surface, that's two PRs unless they're genuinely coupled.
- Commit messages follow the existing style — terse, lowercased prefix
  (`feat:`, `fix:`, `ci:`, `docs:`, `refactor:`), present tense, no trailing
  period. The body (when present) explains *why*, not *what*.

## Adding a detector

1. Pick the right pass:
   - **Deterministic regex + checksum** (`crates/pii-core/src/regex_pass.rs`):
     identifiers with a verifiable shape (Luhn, mod-11, mod-89, mod-10). Score
     `1.0` (or `0.9` for shape-only IDs like IPv4).
   - **Secrets / credentials** (`crates/pii-core/src/secrets.rs`): provider
     prefixes, PEM blocks, JWTs, `keyword=VALUE` assignments. Score `1.0`.
   - **Identity denylist** (`crates/pii-core/src/identity.rs`): operator-supplied
     literal terms loaded from `PII_IDENTITY_FILE` / `PII_IDENTITY_TERMS`.
   - **Contextual NER** (`crates/pii-core/src/ner.rs`): for entities only a
     model can catch (free-form names, addresses, organisations).
2. Pick an `entity_type` from the existing set if one fits; otherwise document
   the new label in `README.md` and the OpenAPI spec.
3. Add tests covering at least one positive case, one negative case, and one
   boundary case (off-by-one in the span; mid-word; UTF-8 multi-byte boundary).
4. If the detector can produce overlapping spans with another pass, verify
   `merge::merge_spans` handles them — longer span wins.

## Reporting bugs

- **Security-sensitive bugs:** follow `SECURITY.md`. Do not open a public
  issue.
- **Everything else:** GitHub Issues. Include a minimal reproducer (input text,
  expected vs actual finding/redaction). Redact any *real* PII before posting —
  use the `--stdin` mode against the service to scrub your repro first if you
  need to.

## Releasing (maintainers)

Tagged releases (`vX.Y.Z`) trigger `.github/workflows/release.yml`, which builds
a multi-arch Docker image, pushes it to GHCR, generates an SBOM, and signs the
image with cosign keyless. The `pii-client` crate is published to crates.io
from the same tag.

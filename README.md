# pii-svc — sovereign PII detection & redaction (Rust)

![pii-svc social preview](assets/social-card.png)

[![tests](https://github.com/sanguinehost/pii-svc/actions/workflows/tests.yml/badge.svg)](https://github.com/sanguinehost/pii-svc/actions/workflows/tests.yml)
[![codeql](https://github.com/sanguinehost/pii-svc/actions/workflows/codeql.yml/badge.svg)](https://github.com/sanguinehost/pii-svc/actions/workflows/codeql.yml)
[![licence](https://img.shields.io/badge/licence-Apache--2.0-blue.svg)](LICENSE)

`pii-svc` is a self-hosted HTTP service (and a workspace of Rust crates) for
detecting and redacting personally-identifiable information in free-form text.
It is designed for **sovereign deployments** — no managed cloud, no data egress,
permissive-only dependencies, single static binary.

```text
GET  /healthz                       -> 200  ok
POST /redact   { "text": "..." }    -> 200  { "redacted_text": "...",
                                              "findings": [
                                                { "entity_type", "start", "end", "score" }, ...
                                              ] }
```

`findings` offsets are **byte offsets into the original `text`** (`end`
exclusive); `redacted_text` is the input with every detected span replaced by
`[ENTITY_TYPE]`. Optional bearer auth: set `PII_SVC_TOKEN` and `/redact` then
requires `Authorization: Bearer <token>`.

## How it detects

Five passes (the fifth opt-in), then merge — on overlap the **longer span wins**:

1. **Deterministic regex + checksum** (`pii-core::regex_pass` + `pii-core::intl`,
   score `1.0`, IPs / shape-only IDs `0.9`):
   `EMAIL_ADDRESS`, `IP_ADDRESS` (IPv4 **and** IPv6), `PHONE_NUMBER` (AU, US/NANP,
   and international E.164), `CREDIT_CARD` (Luhn-validated), `AU_TFN` (9 digits,
   weighted mod-11 — weights 1,4,3,7,5,8,6,9,10), `AU_ABN` (11 digits, subtract 1
   from the first digit then weighted mod-89 — weights
   10,1,3,5,7,9,11,13,15,17,19), `AU_MEDICARE` (weights 1,3,7,9,1,3,7,9 on the
   first 8 digits, sum % 10 == 9th digit).

   **International identifiers** (`pii-core::intl`) — checksum-validated where a
   public algorithm exists (ISO 7064, Verhoeff, Luhn, mod-11 / mod-97): `US_SSN`,
   `IBAN`, `UK_NHS` / `UK_NINO`, `ES_DNI` / `ES_NIE`, `FR_NIR`, `PL_PESEL` /
   `PL_NIP`, `NL_BSN`, `DE_STEUER_ID`, `IT_CF`, `KR_RRN`, `SG_NRIC`, `CN_RIC`,
   `IN_PAN` / `IN_AADHAAR`, `JP_MYNUMBER` / `JP_CORP`, `TR_TCKN`, `TH_NID`,
   `TW_NID`, `NZ_IRD`, `IL_ID`, `AE_EID`, `SA_ID`, plus `URL`. Locales with no
   public checksum (`ID_NIK`, `MY_NRIC`, `VN_CCCD`, `PH_TIN`) and collision-prone
   bare-digit IDs are **context-gated** — only emitted near a matching keyword —
   to hold precision.

2. **Secrets / credentials** (`pii-core::secrets`, score `1.0`):
   PEM private-key blocks (`PRIVATE_KEY`), provider API-key prefixes (Anthropic,
   OpenAI, GitHub, GitLab, AWS, Google, Slack, Stripe, Shopify, SendGrid,
   Twilio, Mailgun, Mailchimp; `API_KEY`), JWTs (`JWT`), and `keyword=VALUE`
   credential assignments (`SECRET`). Shape-only detection — no live
   verification. This is the sovereign trufflehog/gitleaks replacement; the
   same detectors back the `pii-svc scan` subcommand for CI gating.

3. **Identity denylist** (`pii-core::identity`, score `1.0`):
   operator-supplied literal names / handles loaded from `PII_IDENTITY_FILE` or
   `PII_IDENTITY_TERMS`, redacted as `PERSON` / `USERNAME` / `HOST`. Empty by
   default — the service stays generic until you opt in.

4. **Contextual NER** (`pii-core::ner`, score ≈ `0.6`):
   a **GLiNER-PII ONNX model** run through [`gline-rs`][gline-rs] (the Rust
   GLiNER inference engine; ONNX via `ort`). GLiNER is zero-shot: it's given
   the text plus a fixed PII label set (person name, street address,
   organization, date of birth, passport / driver-licence / bank-account
   numbers, username, password) and returns spans for the contextual things
   regex can't catch. The model (`PII_MODEL_ID`, default
   [`knowledgator/gliner-pii-base-v1.0`][gliner-pii] — Apache-2.0, ~60 PII
   categories, CPU-friendly; alternative `urchade/gliner_multi_pii-v1`) is
   downloaded from the Hugging Face Hub on first run into a cache dir
   (`HF_HOME`), or you can pre-mount it. The NER pass is gated by `PII_NER`
   (default `true`) and is **fail-soft** — if the model can't be
   downloaded/loaded, the service logs a warning and runs on the deterministic
   passes alone instead of crashing.

5. **The resonance web** (`pii-core::resonance`, **opt-in** via `PII_RESONANCE`,
   score `0.8`): a single detector that replaces *all* of the above — no regex,
   no trie, no ONNX, no stages. It models ordinary **prose** once (the seen
   8-byte windows, a hashmap) and flags every span the prose model has never
   produced. PII is "not prose," so one pass catches structured IDs, random
   secrets (including formats nobody has invented yet), **and** names/addresses
   at **284 MB/s** with no model to ship. One register-hash + one memory load
   per byte — see **[`docs/RESONANCE.md`](docs/RESONANCE.md)** for why this is
   10–28× faster than every competitor from first principles. Point
   `PII_RESONANCE_PROSE` at a representative corpus to tune precision; with
   `PII_RESONANCE` off, behaviour is byte-identical to the prior release.

### Performance (same machine, same 2000-doc corpus, scored vs gold)

| detector | MB/s | recall | precision | mechanism |
|---|---:|---:|---:|---|
| cloakrs | 10.1 | 77.7% | 100.0% | regex + checksums |
| worka | 16.2 | 80.8% | 68.9% | regex |
| pii-svc (default tier) | 21.7 | 88.2% | 98.8% | regex + checksum + secrets |
| **pii-svc — resonance web** | **284.4** | **97.2%** | 99.9% | one hashmap, one load/byte |

The detection cost is **constant per byte and data-independent** (no search to
vary with content) — ~5.5 cycles/byte; producing the redacted copy is a further
`O(text)` rewrite at ~280 MB/s. The full rationale is in
[`docs/RESONANCE.md`](docs/RESONANCE.md).

[gline-rs]: https://crates.io/crates/gline-rs
[gliner-pii]: https://huggingface.co/knowledgator/gliner-pii-base-v1.0

### Caveats — read before you trust this for high-stakes data

- **GLiNER bias.** The NER pass inherits the model's training distribution: it
  misses novel, domain-specific, and cross-lingual entities (Aboriginal
  names / place names, unusual address forms, non-English text, niche
  identifiers). **Health, justice, and Aboriginal-heritage data needs a human
  in the loop** — treat `pii-svc` output as a first pass, not a guarantee.
- **Microsoft Presidio is the documented fallback for breadth.**
  [Presidio](https://github.com/microsoft/presidio) (Python, MIT) ships a much
  wider recognizer set (spaCy/transformers NER + dozens of pattern recognizers
  + context enhancement). Where the GLiNER model's coverage isn't enough, run
  Presidio alongside (or instead). The wire contract is endpoint-shaped, so a
  thin Presidio adapter that emits `{redacted_text, findings}` plugs in the
  same way.
- **The `pii` / `redact` / `presidio` crates on crates.io are toys** —
  single-regex demos, abandoned, or wrappers around nothing. Don't use them.
  `gline-rs` + a real GLiNER-PII model is the actual Rust-native option;
  Presidio is the breadth fallback.
- `gline-rs` is young and its public API has moved between releases. Everything
  `gline-rs`-specific is isolated in `crates/pii-core/src/ner.rs`, behind the
  `ner` cargo feature and the `PII_NER` env flag — see the module docs there
  for the call sites to revisit on a bump.

## Run it

### Docker (build from source)

```bash
cp .env.example .env          # set PII_SVC_TOKEN; optionally PII_MODEL_ID / HF_TOKEN / PII_NER
docker compose up -d --build  # rust:1.82 builder -> debian-bookworm-slim runtime
docker compose logs -f pii-svc

curl http://127.0.0.1:7780/healthz
curl -s http://127.0.0.1:7780/redact -H 'content-type: application/json' \
     -d '{"text":"email jane.doe@example.com, TFN 123456782, call 0412 345 678"}' | jq
# with auth:  -H "authorization: Bearer $PII_SVC_TOKEN"
```

The compose service binds to `127.0.0.1:7780` — front it with a reverse proxy +
TLS before exposing it. The model cache lives in the `pii-model-cache` volume.

### Pre-built image (GHCR)

Once a release is tagged, the image is published to
`ghcr.io/sanguinehost/pii-svc:<tag>` (multi-arch: `linux/amd64`, `linux/arm64`)
with a cosign keyless signature and an attached SBOM:

```bash
docker pull ghcr.io/sanguinehost/pii-svc:latest
cosign verify ghcr.io/sanguinehost/pii-svc:latest \
  --certificate-identity-regexp 'https://github.com/sanguinehost/pii-svc/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

### Kubernetes (Helm)

A production Helm chart lives in [`charts/pii-svc/`](charts/pii-svc/) — a
highly-available deployment exposed through the **Gateway API** (an `HTTPRoute`),
with an HPA, a PodDisruptionBudget, soft pod-anti-affinity, and hardened
pod-security defaults (non-root, read-only root FS, dropped capabilities).

```bash
# deterministic tier (no model) — fast, offline, trivially HA
helm install pii-svc charts/pii-svc -n pii --create-namespace \
  --set auth.token="$(openssl rand -hex 32)"

# expose it through your cluster Gateway
helm upgrade pii-svc charts/pii-svc -n pii \
  --set gateway.enabled=true \
  --set gateway.parentRefs[0].name=public-gateway \
  --set gateway.parentRefs[0].namespace=gateway-system \
  --set 'gateway.hostnames[0]=pii.example.com'
```

NER is **off by default** in the chart (the deterministic tier needs no model and
cold-starts fast); enable it with `--set config.ner.enabled=true` and budget the
startup probe for the first-boot model download. Full values + HA / NER guidance:
[`charts/pii-svc/README.md`](charts/pii-svc/README.md).

### Without Docker

```bash
cargo run -p pii-svc            # reads the same PII_* env vars; listens on 0.0.0.0:${PII_SVC_PORT:-7780}

# regex/checksum only, no ONNX, no model download:
PII_NER=false cargo run -p pii-svc
# ...or compile the NER pass out entirely:
cargo run -p pii-svc --no-default-features
```

> `ort` (pulled in by `gline-rs` when the `ner` feature is on) needs an ONNX
> Runtime shared library at run time; by default it downloads a prebuilt one at
> build time. Set `ORT_LIB_LOCATION` / `ORT_DYLIB_PATH` to vendor it. A
> `--no-default-features` build has no ONNX dependency at all.

### Batch & scan modes

`pii-svc` is also a CLI when invoked with a subcommand:

```bash
# redact a corpus through stdin (no HTTP round-trip)
cat notes.md | pii-svc --stdin > notes.redacted.md

# recursive scan — exits non-zero if any credential is found (CI gate)
pii-svc scan .
# path/to/file.rs:42  API_KEY  [SECRET]
# path/to/file.rs:88  EMAIL_ADDRESS
# scanned 128 files — 3 findings {"API_KEY": 1, "EMAIL_ADDRESS": 2}
# FAIL: 1 credential finding(s)
```

The `scan` mode is the sovereign trufflehog/gitleaks replacement — same
detectors as the redact API; the workspace itself runs `pii-svc scan` in CI.

## Integrations

### Rust SDK (`pii-client`)

```toml
[dependencies]
pii-client = "0.1"
```

```rust
let client = pii_client::Client::new("http://127.0.0.1:7780")?
    .with_token(std::env::var("PII_SVC_TOKEN").ok());
let resp = client.redact("email jane.doe@example.com").await?;
println!("{}", resp.redacted_text);
for f in &resp.findings {
    println!("{} [{}..{}] ({:.2})", f.entity_type, f.start, f.end, f.score);
}
```

See `crates/pii-client/` for the full API.

### Pademelon

`pii-svc` speaks the same `{text} -> {redacted_text, findings}` contract as the
[`pademelon-pii-worker`](https://github.com/sanguinehost/pademelon)
Cloudflare Worker, so pademelon (and anything else built against that contract)
can swap between the two:

```bash
PADEMELON_PII_BACKEND=pii-svc
PADEMELON_PII_ENDPOINT=http://pii-svc:7780/redact     # or http://127.0.0.1:7780/redact
# PADEMELON_PII_TOKEN=<the PII_SVC_TOKEN you set>     # if auth is on
```

The Cloudflare Worker is the edge / interim backend; `pii-svc` is the
self-hosted-Rust one for sovereign deployments.

## Apps — local GUI + edge Worker

The same `pii-core` engine also ships as an **app** and an **edge Worker** — one
Rust core, reused on every surface:

- **[`app/`](app) — a [Dioxus](https://dioxuslabs.com) app (web · desktop ·
  Android · iOS, no auth).** Paste text, get it redacted, copy/download the
  result. `pii-core` is compiled in (`--no-default-features`, so the pure-Rust
  passes — regex+checksum, secrets, intl IDs, identity denylist, resonance — and
  **no model**), so **redaction runs entirely on the device**: WebAssembly in the
  browser tab, native on desktop/mobile. No upload, no account, no telemetry. The
  web target is built & verified in CI; desktop/mobile are wired and build with a
  `dx` one-liner where the SDKs exist.

- **[`worker/`](worker) — a [workers-rs](https://github.com/cloudflare/workers-rs)
  Cloudflare Worker.** It serves the static web app from the edge (so the public
  URL is as private as the local build — redaction is still client-side) **and**
  exposes the same `POST /redact` contract for programmatic clients
  (stateless, no-auth, open-CORS).

```bash
cd app    && dx serve --web                 # the local GUI, hot-reloading
cd worker && ./build-assets.sh && npx wrangler deploy   # host the app + /redact at the edge
```

Both are their own cargo workspaces (they target wasm32 and build with `dx` /
`worker-build`), so they're `exclude`d from the service workspace and built by the
separate [`apps`](.github/workflows/apps.yml) CI workflow.

## Layout

```
Cargo.toml                      workspace root (resolver 2; members = crates/*)
crates/pii-core/                lib: regex+checksum, international IDs (intl), secrets, identity denylist, NER, resonance web, span-merge, hash, wire types
crates/pii-svc/                 bin: the axum HTTP server (GET /healthz, POST /redact, optional bearer auth)
crates/pii-client/              lib: async Rust SDK for the HTTP API
app/                            Dioxus app (web/desktop/android/ios) — redacts on-device, no auth
worker/                         Cloudflare Worker — serves the app + POST /redact at the edge
openapi.yaml                    OpenAPI 3.1 spec for /healthz and /redact
Dockerfile                      multi-stage: rust:1.82 builder -> debian-bookworm-slim runtime
docker-compose.yml              the pii-svc service + pii-model-cache volume; 127.0.0.1:7780
.env.example                    env for compose
deny.toml                       cargo-deny — permissive licences only, vulnerabilities denied
deploy/                         OpenTofu (Proxmox VM) + Ansible (deploy the compose stack)
charts/pii-svc/                 Helm chart — HA Kubernetes deploy via Gateway API (HTTPRoute), HPA, PDB
.github/workflows/              ci (fmt/clippy/test/deny), codeql, semgrep, release, scan, helm
```

### Env vars

| var | default | meaning |
|---|---|---|
| `PII_SVC_PORT` | `7780` | listen port |
| `PII_SVC_TOKEN` | *(unset)* | if set, `POST /redact` requires `Authorization: Bearer <token>` |
| `PII_REGEX` | `true` | run the deterministic regex+checksum pass |
| `PII_NER` | `true` | run the GLiNER-PII contextual NER pass (fail-soft if the model won't load) |
| `PII_RESONANCE` | `false` | run the resonance web ([`docs/RESONANCE.md`](docs/RESONANCE.md)) — the prose-membership detector (284 MB/s, no model) |
| `PII_RESONANCE_PROSE` | *(bundled English)* | path to a representative prose corpus for the resonance model (the larger/closer to your traffic, the higher the precision) |
| `PII_IDENTITY` | `true` | run the identity-denylist pass (idle until `PII_IDENTITY_FILE` / `PII_IDENTITY_TERMS` is set) |
| `PII_IDENTITY_FILE` | *(unset)* | path to a newline-delimited identity-denylist file |
| `PII_IDENTITY_TERMS` | *(unset)* | inline `;`-separated identity-denylist terms |
| `PII_MODEL_ID` | `knowledgator/gliner-pii-base-v1.0` | HF Hub repo for the GLiNER-PII model |
| `PII_LABELS` | *(built-in PII set)* | comma-separated override of the NER entity labels |
| `HF_TOKEN` | *(unset)* | Hugging Face token (gated repos / rate limits) |
| `HF_HOME` | *(`hf-hub` default)* | model cache dir (the compose volume mounts `/var/cache/pii-model`) |
| `RUST_LOG` | `info` | `tracing` EnvFilter |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | *(unset)* | OTLP/HTTP collector endpoint for span export |
| `OTEL_SERVICE_NAME` | `pii-svc` | resource `service.name` for exported spans |

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). Security issues: see
[`SECURITY.md`](SECURITY.md) — please don't open a public issue.

## Licence

Apache-2.0 ([`LICENSE`](LICENSE)). Permissive-only dependency posture — see
[`deny.toml`](deny.toml). `gline-rs` and the default GLiNER-PII models are
Apache-2.0; Presidio (the documented fallback) is MIT. No AGPL / BUSL / SSPL /
Elastic-licence code anywhere in here.

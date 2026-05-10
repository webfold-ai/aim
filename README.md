# pii-svc — sovereign PII detection & redaction (Rust)

A self-hosted PII detector/redactor for the TWN / Tasmanian Cloud platform. It is a **drop-in
backend for [pademelon](../pademelon/)**: it speaks the exact same wire contract as the existing
`pademelon-pii-worker` (the Cloudflare Worker in the `pademelon` repo), so you can point pademelon
at either one.

```text
GET  /healthz                       -> 200  ok
POST /redact   { "text": "..." }    -> 200  { "redacted_text": "...",
                                              "findings": [ { "entity_type", "start", "end", "score" }, ... ] }
```

`findings` offsets are **byte offsets into the original `text`** (`end` exclusive); `redacted_text`
is the input with every detected span replaced by `[ENTITY_TYPE]`. Optional bearer auth: set
`PII_SVC_TOKEN` and `/redact` then requires `Authorization: Bearer <token>`.

## How it detects

Two passes, merged — on overlap the **longer span wins** (same rule as the Worker):

1. **Deterministic regex + checksum** (`pii-core::regex_pass`, score `1.0`, IPs `0.9`) — ported
   verbatim from `pademelon-pii-worker`:
   `EMAIL_ADDRESS`, `IP_ADDRESS` (IPv4), `PHONE_NUMBER` (AU formats), `CREDIT_CARD` (Luhn-validated),
   `AU_TFN` (9 digits, weighted mod-11 — weights 1,4,3,7,5,8,6,9,10), `AU_ABN` (11 digits, subtract
   1 from the first digit then weighted mod-89 — weights 10,1,3,5,7,9,11,13,15,17,19),
   `AU_MEDICARE` (weights 1,3,7,9,1,3,7,9 on the first 8 digits, sum % 10 == 9th digit).

2. **Contextual NER** (`pii-core::ner`, score ≈ `0.6`) — a **GLiNER-PII ONNX model** run through
   [`gline-rs`](https://crates.io/crates/gline-rs) (the Rust GLiNER inference engine; ONNX via
   `ort`). GLiNER is zero-shot: it's given the text plus a fixed PII label set (person name, street
   address, organization, date of birth, passport / driver-licence / bank-account numbers, username,
   password) and returns spans for the contextual things regex can't catch. The model
   (`PII_MODEL_ID`, default `knowledgator/gliner-pii-base-v1.0` — Apache-2.0, ~60 PII categories,
   CPU-friendly; alternative `urchade/gliner_multi_pii-v1`) is downloaded from the Hugging Face Hub
   on first run into a cache dir (`HF_HOME`), or you can pre-mount it. The NER pass is gated by
   `PII_NER` (default `true`) and is **fail-soft** — if the model can't be downloaded/loaded, the
   service logs a warning and runs on the regex/checksum pass alone instead of crashing.

### Caveats — read before you trust this for high-stakes data

- **GLiNER bias.** The NER pass inherits the model's training distribution: it misses novel,
  domain-specific, and cross-lingual entities (Aboriginal names/place names, unusual address forms,
  non-English text, niche identifiers). **Health, justice, and Aboriginal-heritage data needs a
  human in the loop** — treat `pii-svc` output as a first pass, not a guarantee.
- **Microsoft Presidio is the documented fallback for breadth.** [Presidio](https://github.com/microsoft/presidio)
  (Python, MIT) ships a much wider recognizer set (spaCy/transformers NER + dozens of pattern
  recognizers + context enhancement). Where the GLiNER model's coverage isn't enough, run Presidio
  alongside (or instead). pademelon's contract is endpoint-shaped, so a thin Presidio adapter that
  emits `{redacted_text, findings}` plugs in the same way.
- **The `pii` / `redact` / `presidio` crates on crates.io are toys** — single-regex demos, abandoned,
  or wrappers around nothing. Don't use them. `gline-rs` + a real GLiNER-PII model is the actual
  Rust-native option; Presidio is the breadth fallback.
- `gline-rs` is young and its public API has moved between releases. Everything `gline-rs`-specific
  is isolated in `crates/pii-core/src/ner.rs`, behind the `ner` cargo feature and the `PII_NER` env
  flag — see the module docs there for the call sites to revisit on a bump.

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

The compose service binds to `127.0.0.1:7780` — front it with a reverse proxy + TLS before
exposing it. The model cache lives in the `pii-model-cache` volume.

### Without Docker

```bash
cargo run -p pii-svc            # reads the same PII_* env vars; listens on 0.0.0.0:${PII_SVC_PORT:-7780}

# regex/checksum only, no ONNX, no model download:
PII_NER=false cargo run -p pii-svc
# ...or compile the NER pass out entirely:
cargo run -p pii-svc --no-default-features
```

> `ort` (pulled in by `gline-rs` when the `ner` feature is on) needs an ONNX Runtime shared
> library at run time; by default it downloads a prebuilt one at build time. Set
> `ORT_LIB_LOCATION` / `ORT_DYLIB_PATH` to vendor it. A `--no-default-features` build has no ONNX
> dependency at all.

### Wiring pademelon at it

pademelon already targets the `{ "text": ... } -> { "redacted_text", "findings" }` contract. Point
its PII backend at this service instead of the Worker:

```bash
# in pademelon's config / env
PADEMELON_PII_BACKEND=pii-svc
PADEMELON_PII_ENDPOINT=http://pii-svc:7780/redact     # or http://127.0.0.1:7780/redact
# PADEMELON_PII_TOKEN=<the PII_SVC_TOKEN you set>     # if auth is on
```

The `pademelon-pii-worker` (Cloudflare, in the `pademelon` repo) stays as the **edge / interim**
backend behind the same contract — `pii-svc` is the self-hosted-Rust one for sovereign deployments.

## Layout

```
Cargo.toml                      workspace root (resolver 2; members = crates/*)
crates/pii-core/                lib: regex+checksum pass, gline-rs/GLiNER NER wrapper, span-merge, wire types
crates/pii-svc/                 bin: the axum HTTP server (GET /healthz, POST /redact, optional bearer auth)
Dockerfile                      multi-stage: rust:1.82 builder -> debian-bookworm-slim runtime
docker-compose.yml              the pii-svc service + pii-model-cache volume; 127.0.0.1:7780
.env.example                    env for compose
deny.toml                       cargo-deny — permissive licences only
deploy/                         OpenTofu (Proxmox VM) + Ansible (deploy the compose stack) — see deploy/README.md
```

### Env vars

| var | default | meaning |
|---|---|---|
| `PII_SVC_PORT` | `7780` | listen port |
| `PII_SVC_TOKEN` | *(unset)* | if set, `POST /redact` requires `Authorization: Bearer <token>` |
| `PII_REGEX` | `true` | run the deterministic regex/checksum pass |
| `PII_NER` | `true` | run the GLiNER-PII contextual NER pass (fail-soft if the model won't load) |
| `PII_MODEL_ID` | `knowledgator/gliner-pii-base-v1.0` | HF Hub repo for the GLiNER-PII model |
| `PII_LABELS` | *(built-in PII set)* | comma-separated override of the NER entity labels |
| `HF_TOKEN` | *(unset)* | Hugging Face token (gated repos / rate limits) |
| `HF_HOME` | *(`hf-hub` default)* | model cache dir (the compose volume mounts `/var/cache/pii-model`) |
| `RUST_LOG` | `info` | `tracing` EnvFilter |

## Licence

Apache-2.0 (`LICENSE`). Permissive-only dependency posture — see `deny.toml`. `gline-rs` and the
default GLiNER-PII models are Apache-2.0; Presidio (the documented fallback) is MIT. No AGPL / BUSL
/ SSPL / Elastic-licence code anywhere in here.

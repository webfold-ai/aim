# Security policy

`pii-svc` is a PII detection and redaction service. A vulnerability here can
mean the difference between sensitive data staying in scope and leaking into a
downstream LLM, log pipeline, or analytics store. We take reports seriously.

## Reporting a vulnerability

**Do not open a public GitHub issue.** Use either:

1. **GitHub private vulnerability reporting**:
   <https://github.com/sanguinehost/pii-svc/security/advisories/new> — the
   preferred path. It gives us a private fork to coordinate the fix in.
2. **Email**: `security@sanguinehost.com` (PGP key on request).

Please include:

- The version / commit SHA you tested against.
- A minimal reproducer — input text (with any real PII scrubbed), the
  configured `PII_*` env vars, and the observed vs expected response.
- The impact you believe the issue has (e.g. "PII passes through unredacted",
  "the bearer-token check can be bypassed", "the service can be crashed by a
  crafted request").

You should get an acknowledgement within **3 business days**. We aim to ship a
fix or mitigation within **30 days** of triage for high-severity issues; less
severe issues are batched into the next release.

## Scope

In scope:

- Detection bypasses: input that should be redacted but isn't, in a way that
  generalises (a single missed name in one sentence is a detection bug for the
  issue tracker; a class of inputs that systematically evades a detector is a
  security report).
- Output corruption: spans returned with byte offsets that don't line up with
  the input, or `redacted_text` that contains a fragment of the un-redacted
  span.
- Auth / authn issues with the bearer-token check.
- Denial of service via crafted input (regex catastrophic backtracking, model
  OOM, large-payload behaviour) — but see "Out of scope" for the load-shedding
  caveat.
- Build-time supply-chain issues in the workspace (`Cargo.toml`, lockfile if
  committed, Dockerfile, GitHub Actions workflows).

Out of scope:

- Findings against the **GLiNER-PII model itself** (model bias, training-data
  coverage gaps that are documented in the README's "Caveats" section). Report
  these upstream to the model publisher; we'll happily link.
- Lack of rate-limiting in the bundled service. `pii-svc` is intended to run
  behind a trusted ingress (reverse proxy, mesh, or in-cluster); the README and
  `docker-compose.yml` explicitly bind to `127.0.0.1`. If you find a DoS vector
  that operates at *application* layer (not "I sent 10k req/s"), it's in scope.
- Missing TLS — the service speaks HTTP; TLS termination is the deployer's
  job. The deploy/ scripts assume a reverse proxy.
- Issues that require the operator to deliberately misconfigure the service
  (e.g. setting `PII_NER=false` and `PII_REGEX=false`).

## Disclosure

We follow coordinated disclosure. Once a fix is available we'll:

1. Publish a GitHub Security Advisory with a CVE (where applicable) and credit
   the reporter (unless they prefer anonymity).
2. Push the fix to `main` and cut a patch release tag.
3. Update `CHANGELOG.md` with the advisory link.

Thank you for helping keep `pii-svc` trustworthy.

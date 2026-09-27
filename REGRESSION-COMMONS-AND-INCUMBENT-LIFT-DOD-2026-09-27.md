# Regression Commons & Definition of Done — Incumbent-Lifted Features

**Status as of 2026-09-27**: this document defines a concept that did not previously exist. A workspace-wide search found no "regression commons," "benchmark commons," or equivalent domain-agnostic parity harness anywhere — only four siloed, single-domain benchmark repos that don't talk to each other, and one strong template (the wallet stack's C1–C14 decisive-challenges doc) that was never generalized past wallets. This document generalizes it and applies it to every feature currently being lifted or vendored from an incumbent.

---

## 1. What already exists (so nothing here duplicates it)

| Repo/doc | Domain | Mechanics worth reusing |
|---|---|---|
| `webfold-bench` | Web extraction vs Firecrawl/Maxun/Crawl4AI/OpenSERP/Steel/NEEDLE | Offline fixture corpus under `bench/competitive/` |
| `relayfold-bench` | Proxy vs Envoy/HAProxy/Nginx/Pingap/Traefik | Per-competitor config directories + on-disk binary `vendor-check/` |
| `memorybench` | Memory retrieval (BEIR/LongBench/HotpotQA/etc.) | A real **unified harness** (`memorybench-harness`) running 30 adapters through one binary — the closest existing thing to "one runner, many candidates" |
| `spbench` | Persona-driven agent tasks | webfold as the CDP driver, modelfold as model-under-test |
| `caretaker-bench` | Unknown — real Rust crate (`src/`, `benches/`), no README | Purpose unconfirmed; investigate before building a parallel thing — it may already be intended as this home |
| `wallet-backend-decisive-challenges-and-chimera-2026-09-27.md` | Wallet/ledger candidates only | **The actual template**: C1–C14 numbered challenges in RFC 2119 language, run against the *same fixed workload* per candidate, explicit pass bars, an explicit stop-rule table gating when a fork is even allowed, and the honesty to say plainly "No backend challenge in this document has been run." |

None of these are unified. This document is the generalization the wallet doc's own rigor deserves, applied to every incumbent lift, not just ledgers.

---

## 2. The five-part Definition of Done

No feature lifted, vendored, or reimplemented from an incumbent is complete until **all five** hold. A feature with code but without these is "shipped," not "done."

1. **Regression parity** — the same fixed test corpus runs against both our implementation and a reference capture of the incumbent's real behavior, and passes on ours. Where no corpus exists yet for a domain, building one (fixtures + expected outputs) is part of the work, not a precondition someone else owes you.
2. **API / feature-set parity** — same interface surface as the incumbent, or a documented, deliberate deviation with a migration note explaining why.
3. **Behavioral parity, same-or-faster** — same outputs for the same inputs, and latency/throughput at or better than the incumbent's measured baseline. Measured, not assumed.
4. **Security** — a real security review: secrets handling, injection surface, auth-boundary correctness. Route through caretaker's existing PCI-DSS/ISO 27001/9001/42001/SOC2 evidence pipeline where the feature touches anything compliance-relevant, rather than inventing a parallel review process.
5. **Integration** — actually wired into **telos** (policy gate — Cedar/GoRules/OPA sees and can deny the action), **memoryfold** (evidence/context is filed somewhere durable), **conduit** (reachable through MCP federation, subject to `operately_gate()`), and **ptyktos-coding-agent** (the tool surface agents actually use). Standalone code sitting next to the stack, unreachable by any of the four, is not integrated.

---

## 3. The actual feature set being lifted — enumerated, not just named

| Source | Feature actually being lifted (not just the crate name) | Adopt/hold/defer |
|---|---|---|
| **hyperswitch-prism** | Unified abstraction over 100+ PSP connectors — one Rust API surface instead of bespoke per-provider integration | Adopt |
| **decision-engine (GSM crate)** | Gateway Selection Matrix — error-code-driven routing/retry/fallback decisions sitting between Cedar authorization and the outbound PSP call | Adopt |
| **superposition** | Progressive, percentage-based config rollout/feature-flagging | Adopt, feeds caretaker |
| **invokr** | Durable, Postgres/pg_cron-backed job scheduling with retries | Adopt, feeds caretaker |
| **agent-distro + AI** | Nix-based reproducible packaging/distribution for `pi` | Adopt |
| **agent-plugins.org** | A standardized plugin manifest/format for extending ptyktos-coding-agent/conduit | Adopt |
| **olai** | Event-bus-style plugin dispatch architecture | Lift the pattern, reimplement — do not vendor source |
| **replay-cli** | Session replay/browsing TUI over local agent logs | Lift the pattern → became `pi log` |
| **lumos** | LLM-assisted "explain this failure" debugging flow | Lift the pattern → proposed `pi debug verify --explain`, not built |
| **TigerBeetle** (ledger layer, deferred) | Explicit pending-fund reservation, balance invariants, linked atomic operations | Not adopted — revisit only if Formance's storage layer demonstrates a real bottleneck |
| **Formance EE** (Wallets/Flows/Reconciliation) | Packaged wallet lifecycle + reconciliation flows | **License-excluded from lift** — the features are wanted, the EE code cannot be used. This means building equivalent capability from scratch in Formance CE + our own Rust layer, then holding it to the same regression bar as a documented model of EE's real behavior — this is new engineering, not integration work |

---

## 4. Honest status against the five-part bar, today

| Feature | Regression corpus? | API parity checked? | Perf measured? | Security reviewed? | Integrated (telos/memoryfold/conduit/ptyktos-coding-agent)? |
|---|---|---|---|---|---|
| decision-engine/GSM | No | No | No | No | Partial — wired into telos-policy's routing.rs with one Cedar-gate test; not yet reachable via conduit or filed to memoryfold |
| hyperswitch-prism | No | No | No | No | No — debugged locally, not committed anywhere |
| invokr → caretaker | No | No | No | No | Partial — real HTTP client + CLI subcommand in an unmerged worktree; not yet wired to telos or memoryfold |
| pi log (replay-cli) | No | N/A (new tool, not a parity target) | No | No | Yes — it's part of ptyktos-coding-agent itself |
| superposition, agent-distro, agent-plugins.org, olai, lumos | No | No | No | No | No — zero code exists for any of these |

**Nothing currently clears the five-part bar.** That's not a failure of this quarter's work — it's the honest starting line. The point of writing this down is so nobody claims "done" against a bar that was never defined.

---

## 5. What has to be built before anything can pass this bar

1. A shared fixture/corpus format usable across domains — generalize `webfold-bench`'s `bench/competitive/` fixture pattern and `memorybench-harness`'s single-binary/multi-adapter pattern, since those are the closest existing mechanics.
2. A reference-capture process per incumbent — how do we snapshot hyperswitch-prism's real routing decisions, decision-engine's real GSM outputs, or (if ever revisited) TigerBeetle's real reservation behavior, to diff our implementation against.
3. Resolve what `caretaker-bench` actually is — it has no README and may already be intended as this home. Check before building a parallel harness.
4. Retrofit the features already in flight (GSM routing, invokr scheduling, pi log) against this bar rather than only applying it to new work going forward.

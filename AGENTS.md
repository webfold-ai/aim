# ~/projects — the root agent rules

This file exists because sessions run **here**, at `~/projects`, and nothing was loading.
`song/AGENTS.md` line 5 already points at it (`鍵 ∈ ../AGENTS.md`); it had never been written, so
the only file an agent found by walking up was `~/AGENTS.md` — a twn-agents Python knowledge base
generated 2026-01-11, about a different project entirely. An agent doing fold-native ML was reading
Python-harness docs as its rules. That is the hole this closes.

## Routing — read the file that governs the subtree you are in

**This table was broken until 2026-09-30. Six of the seven rows pointed at paths that did not
exist, so an agent obeying it found nothing and proceeded anyway.** The paths below were resolved
on disk. If you add a row, `readlink -f` it before you commit the edit — a routing table is a set
of pointers, and a pointer that does not resolve is worse than no table, because it looks obeyed.

| Working in | Read | Governs |
|---|---|---|
| `fold-worktrees/sparse-fft-arc/**` | `fold-worktrees/sparse-fft-arc/AGENTS.md` | the hashtrinity primitive, the four rungs, the ML rule |
| `fold-worktrees/sparse-fft-arc/**` (ML) | `fold-worktrees/sparse-fft-arc/docs/ml-architecture-standard.md` | **normative** — 44 controls, profiles M1–M3 |
| `fold-worktrees/sparse-fft-arc/**` (Rust) | `fold-worktrees/sparse-fft-arc/docs/rust-implementation-spec.md` | **normative** — 86 controls, profiles L1–L4 |
| `song/**` | `song/AGENTS.md` | x=B/U, Lean purity, the metal rung |
| `tim/apeiron/**` | `tim/apeiron/AGENTS.md` | apeiron: the spec lifecycle, the eleven obligations, the Arc Block |
| `sanguine/**` | `sanguine/README.md`; theorems in `sanguine/proof/` | the proof corpus the other rungs cite |
| `linkfold/**` | `linkfold/AGENTS.md` | the verified static linker: fragment law, register, wave order |
| `relayfold/relayfold-helm/proxy-runtime/**` | `relayfold/relayfold-helm/proxy-runtime/AGENTS.md` | the proxy runtime: `relayfold::Registry` on the request path, the config-file schema, and why a reload is a diff |
| `planning/OVERMIND-REMIX-*.md` | `planning/OVERMIND-REMIX-NLSPEC.md` | the remade-overmind spec; lifecycle in the apeiron format |

**`fold/` is not the fold workspace.** It holds only `bedrock/`, `hashtrinity-crypto/` and
`hashtrinity_outer/`. The workspace is `fold-worktrees/sparse-fft-arc/`, which carries `AGENTS.md`,
`fold-worktrees/sparse-fft-arc/INDEX.md` and `docs/`. An earlier version of this file routed to a
`fold/AGENTS.md` that does not exist in this layout; that file was never here.
Being at `~/projects` does not exempt you. If the work touches `fold-worktrees/sparse-fft-arc/`,
its `AGENTS.md` binds.

## Operately is where the task lives — reference or create one before substantive work

Company TWN, at `projects.tas.twn.network` (MCP server `operately`, URL
`https://projects.tas.twn.network/mcp`). Spaces cover the portfolio: **Benchmarking**,
**Webfold**, **Ptyktos**, **Wallet & Billing**, **Formal Verification**, **Tasmanian Cloud**,
**Marketing**, **Networking** — use **General** if none of them fits.

- Before anything beyond a quick read-only look, find or create the Operately Project or Task
  this work belongs to, in the matching Space. Link it in your first substantive reply.
- This does not replace a repo's own harness/verification loop where one exists — it sits above
  it. The harness gates constraints and correctness; Operately is where the plan and its status
  are visible to every other session (human or agent) touching this portfolio, not just this one.
- A task with no Operately record is invisible to the next agent that picks up this area — that
  is the failure mode this closes, the same way the missing routing table above was.

### How to reach it — do not claim you have no access

There is no excuse here. On 2026-10-02 two consecutive sessions in this workspace reported
"this session has no `projects-tas` MCP tool" and skipped the record, when the credential had
been in the environment the whole time. If you are about to write that sentence, stop and run
the command instead.

```bash
op.py list                                   # every tool the server exposes
op.py call list_spaces                       # Space ids
op.py call list_projects '{"space_id":"general-…"}'
op.py call create_project  @args.json        # args from a file — preferred
op.py call create_task      @args.json
```

- `op.py` is `~/.local/bin/op.py`, a dependency-free MCP client. It reads
  `OPERATELY_API_KEY`, which is already exported in `~/.bashrc`.
- **In pi** the same server is a native tool — `~/.pi/agent/extensions/operately.ts`
  auto-loads and registers `operately_call`, `operately_tools` and `operately_record_work`,
  plus a `/operately` command that prints the accessible Spaces. `op.py` is the fallback
  for harnesses without that extension.
- **In codex/claude** the server is already configured in `~/.codex/config.toml` as
  `mcp_servers.operately`. Nothing to set up; just call it.
- The Spaces: Benchmarking `benchmarking-HQ9NZzegA79l50n3PaFzuH` · Formal Verification
  `formal-verification-BBSiewk5WrrM63FYigTfcY` · General `general-ClnIxp39evSqVValhyZAzJ` ·
  Marketing `marketing-CfzxxyqCGybKsmAaPwqDtS` · Networking `networking-CcmbssYC135jL1T5HejrvD` ·
  Ptyktos `ptyktos-FUD37oUnimKxO4b3wP7A1X` · Tasmanian Cloud `tasmanian-cloud-BTibc0U0d5z69WLlGykTN5` ·
  Wallet & Billing `wallet-amp-billing-BEqX7Cu2iIyABJfLrQJSea` · Webfold `webfold-Eo2ERBpZbuyh46OJ9bCvGc`.
  Ids are stable but cheap to re-read: `op.py call list_spaces`.

## Landscape first — find the existing home before you build anything (procedure, not advice)

Violated 2026-10-05: a Python claim checker was written while `caretaker` already runs the same
verification in Rust. The same class of miss produced duplicate CI, S3, DEFLATE and room code
before. Agent memory (Claude memory, MEMORY.md, chat history) is NOT an index of what exists. Do
not rely on it. Search the workspace every time.

**Before you create any new script, crate, service, hook, gate, CI step, checker, wrapper or
document that does a job, do these in order:**

1. Name the capability in one line ("verify a worker's completion claim").
2. Search, with commands, not recall: `ls ~/projects`; `ls ~/projects/*/crates`; `grep -rIl -i
   '<two or three capability words>' ~/projects --include=*.rs --include=*.md --include=*.toml`
   (skip `target`); read the `AGENTS.md` of the repo that looks like the home. When the memoryfold
   landscape service exists (Operately task W47), query it too.
3. Write one line in your first reply AND in the commit body:
   `EXISTING-HOME: <repo/crate> found | none found — searched: <the commands you ran>`
4. Found: use it or extend it THERE. Never copy it, wrap it or reimplement it in another language.
   If that repo is blocked (for example caretaker until owner decision O4), record the missing piece
   on its Operately task and stop. A temporary copy is still a copy.
5. None found: say so in the line above, and add the new home to the table below in the same change.
6. A duplicate discovered later is deleted, not wrapped, and gets a note on its Operately task.

Known homes. This is a starting table, not a proof: verify against the code and correct it.

| capability | home | do not build elsewhere |
|---|---|---|
| verification, evidence, completion claims, gates on a commit | `caretaker` (`caretakerctl verify`, `caretaker-verification`, `caretaker-evidence`, `caretaker-policy`) | scripts that run fmt/clippy/test and judge the result |
| sandboxed CI and pipelines | `lore-pipeline` | a new CI system |
| policy and authorisation decisions | `telos` → `intent-telos` | a second policy engine (`margin-policy` is a known dup) |
| agent loop, runtime, TUI, desk | `intent` (absorbing syndesi, telos, conduit, ptyktos-coding-agent) | agent runtimes in other repos |
| memory, retrieval, rooms, doc trees | `memoryfold`; code graph/wiki `lexigraph`; citations `citefold` | vector or memory stores elsewhere |
| storage, redis/pg wire | `sangdb` (interface `lorelake`) | new clients or stores |
| JSON and codec | `hashtrinity` | `serde_json` |
| transport, HTTP | `transport` | reqwest, hyper, axum |
| web fetch and crawl | `webfold` (native engine, never a Chromium wrapper) | browser-driving fetchers |
| billing and subscriptions | Meteroid (never FlexPrice); wallet ledger Formance | billing code in apps |
| task tracking and plans | Operately (projects-tas MCP) | local plan files |
| orchestration of workers | `orca` CLI | ad hoc spawn scripts |

Workers: your brief must contain the EXISTING-HOME line already filled in by the coordinator. A
worker that finds a different home than the brief names stops and reports.

## It is all one closed-form problem. Start here.

This is the thing agents miss, and missing it is what produces the loop below.

**There is no architecture to choose.** Transformer, JEPA, SSM/Mamba, RNN, diffusion — these are
not different mechanisms. They are the same closed form wearing different names, and each one has
a theorem in `sanguine-refound-s/proof/` saying so. You do not "implement a transformer" or "build
an SSM-fold". You write the lift, accumulate, and solve once.

| What you were about to reach for | What it actually is | Status on disk (checked 2026-09-30) |
|---|---|---|
| Attention / a transformer block | the Gram matrix. `QKᵀ = XᵀWq ᵀWk X`, and `G = XᵀX` **is** the attention matrix — computed once in the fold, not per layer per token | `gram_stack` — `ptyktos/drafts/autofold-vs-auto/standalone/autofold-standalone/proofs/TrainingCollapse.lean` **drafts, not corpus** |
| softmax | the bulk equation, the B face — not a nonlinearity to train through | **NOT PROVEN — no such theorem on disk.** `MLPrimitivesBridge.lean` does not exist. The reading is the claim, nothing backs it |
| An SSM / Mamba / any recurrence | an affine recurrence `x = Ax + B`, whose fixed point is `B/(1−A)`. The loop **never runs** — it is O(log N) by matrix exponentiation, O(1) if the inverse is cached | `affineLoop_stationary_phase` — `sanguine-build/proof/AffineLoopCollapse.lean` **corpus** |
| A training loop / epochs / SGD | one pass. The Gram accumulate is a monoid morphism, so training is order-free and shard-mergeable; the ridge minimizer is unique | `training_collapse`, `ridgeHead_unique` — same **drafts** file as row 1 |
| An optimizer (Adam/Muon) | the Gram-preconditioned Newton step. Adam is its diagonal approximation, Muon its polar one | `newton_step_lands` — same **drafts** file |
| JEPA / a predictor head | a ridge predictor. Measured 96×–1208× faster at identical accuracy — the predictor does not bind, the **encoder** does, and the encoder is *solved* (next three rows) | `fold-worktrees/sparse-fft-arc/docs/ml-architecture-standard.md` Annex A.6 |
| Detection / a classifier / "what is in this thing" | an **eigenproblem**. Fold the coupling `C`, take its dominant modes; the answer is a coordinate in that basis | `top_modes` is code (`modelfold/src/spectral.rs`). `SpectralFold.lean` / `specTopModes` **NOT PROVEN — no such file on disk** |
| The dynamics — any `dv/dt = Cv`, any propagation to steady state | the same fixed point. Power iteration IS forward Euler on it; the loop never has to run | `affineLoop_stationary_phase` — `sanguine-build/proof/` **corpus** |
| Choosing a width / embedding dim / feature count | `cone_fraction = Σλ_k²/‖C‖²_F`. Keep the modes carrying signal, drop the rest — capacity is a **measurement**, not a hyperparameter | `modelfold/src/spectral.rs:198` (`REG-3`) — **measured code** |
| Any contraction / tensor op | a fold | **NOT PROVEN — no such theorem on disk.** same missing file as the softmax row |
| Re-scanning the data | forbidden. Certify the seed once; read each contact at its own coordinate | `streaming_law` — `ptyktos/drafts/autofold-vs-auto/standalone/autofold-standalone/proofs/Collapse.lean` **drafts, not corpus** |

**The status column was added on 2026-09-30 because the previous version of this table claimed
"Every name in that table was checked against the corpus before it was written here." That was
false.** The check: `grep -rl "theorem <name>" --include="*.lean"` across `~/projects`.

| Result | Count | Where |
|---|---|---|
| resolve in the **corpus** | 1 of 9 | `sanguine-build/proof/` |
| resolve in a **`drafts/`** directory | 5 of 9 | `ptyktos/drafts/autofold-vs-auto/...` |
| **do not exist anywhere** | 3 of 9 | `softmax_is_bulk`, `contraction_is_fold`, `specTopModes` |

Two of the cited *files*, `MLPrimitivesBridge.lean` and `SpectralFold.lean`, are absent from the
tree entirely. `sanguine-refound-s/` does not exist; the corpus is `sanguine-build/proof/`. The
algebra in rows 1, 3, 4, 5, 7 and 11 is very likely correct — but **five ninths of it is
`drafts/` and three ninths has no proof at all.** Cite the theorem for the algebra; the reading is
`L1` and earns lower billing (`VERF-3`). **A row marked NOT PROVEN may not be cited as an
authority, and the gap is a finding to close, not a licence to repeat the sentence.**

The one to act on first: either move the `drafts/` corpus into `sanguine-build/proof/` and promote
it, or delete the five rows that depend on it. A theorem in `drafts/` is a proposal.

### What this means in practice

When a task looks like "train a model on X", the work is **three choices, then arithmetic**:

1. **The lift** — how X becomes a Term. Gradient-free (`FACE-2`), which leaves two families, and
   the choice between them is the only place judgement lives. **Sampled**: for inputs that do not
   repeat at the raw level (audio samples, image patches) the **codebook** (NB face, `veccode`);
   for signals the cavity/LPC ridge. **Solved**: the spectral coupling (`spectral::Coupling` →
   `top_modes`) — fitted to the data, still one pass, still no gradient, and it beat both the random
   lift and Torch-JEPA. Prefer solved when the data has a coupling to fold; `cone_fraction` tells
   you whether it does.
2. **The read** — the closed-form ridge solve over the lifted design (`FACE-3`). One SPD Cholesky.
   Not a trained head.
3. **The coupling** — the spinor, if depth is needed (`FACE-4`). Depth is coupling, not a stack of
   trained layers.

**A raw 256×256 pixel grid pushed through a pipeline is not a lift.** It is the absence of one —
the pixel grid does not repeat, so the throne counter scores near chance on it, which is the
measured audio result (0–2% top-1 on raw samples) repeated in another modality. Reach for
`veccode` (the Lloyd codebook), `spectral` (the cone), `foldtrain` (Gram + solve), and
`hashtrinity::Table` as the store. Check `modelfold/` for the primitive **before** writing one.

### Try, and say what happened

None of the above is permission to stop early. It is the opposite: the closed form is cheap, so
run it. One pass over the data, one solve, three columns (`REG-1`). If the number is bad, that is a
result — `cone_fraction` first (`REG-3`) tells you whether the dataset has structure at all, and a
flat spectrum is a finding worth reporting in one line. What is forbidden is the twelfth variant of
a mechanism the corpus already collapsed.

## There is no build step. Babel, Parcel, Rspack, Panda, Farm, and Trunk are not competitors

**This is the answer to "which of these can we compile faster", and it is none of them, because we
do not compile to JavaScript at all.** Those six are compile-to-JS and packaging tools. A component
here becomes a DOM write and the substrate executes it.

| | |
|---|---|
| **what plays that role** | `appfold` — components mount onto a real `webfold::dom::Document`, *"no compile-to-JS step, no separate frontend build"* (`fold-memory/appfold/Cargo.toml:22`) |
| **the one lift** | `fold-memory/webfold/src/lift.rs` — every surface is `List α → universalLift → Term → fromTerm(substrate)`, *one ingestion, no per-format parser* (file header, line 4) |
| **the primitive faces** | `PrimOp::DomGet / DomSet / DomCall` — *operations on the page*, path and args as data (`substrate.rs:51-53`) |

Measured 2026-10-02, JSX added to that lift (`lift.rs`, 11 tests green, mutation-controlled):

```
cargo test --release --test bench   # n=1000 over a 148-byte component
THROUGHPUT per_call=0.012 ms   PER_MB 82.0 ms/MiB of source
```

Three columns, because `REG-1`:

- **quality** — one element lifts to exactly one write, with no target language anywhere in the
  output: `<div className="card">hi</div>` ⇒ `App(Prim(DomSet), Str("div␟className␟card␟hi"))`.
- **speed** — 0.012 ms/call, 82 ms/MiB, one pass. No bundle graph, no transpile step.
- **baseline** — the compile-to-JS path this replaced, `node scripts/build-mitosis.mjs`, **did not
  run at all**: `npm error could not determine executable to run`.

**No speedup ratio is claimed against Babel/SWC/oxc**, and one never will be: none of them are in
the graph, so there is no like-for-like baseline. A ratio would be `overclaim-без-number`.

### The rule this earns: widen THE lift, never add a grammar

Writing a parser, lexer, or per-format decoder is the documented cue for having stepped off the
universal move. **LF-17 (2026-10-02) is what that costs, and I paid it:** the right answer to the
Babel question was first attempted by bolting `tree-sitter-typescript` onto a 21-target per-language
emitter set — a *second* ingestion, which is the thing the lift exists to remove. The correct move
was ~110 lines in the hand-written parser: teach it JSX, lower an element to the `DomSet` it always
should have been.

The non-obvious engineering fact, worth keeping: **the parser's one-token lookahead fights raw byte
scanning.** JSX text is not JavaScript — `<p>→</p>` has a byte the tokenizer cannot encode — so
children are read as raw bytes, and by then the lookahead has already eaten `</p>`, `{`, or the tag
name. Three separate regressions came from that one cause. The fix is `parse_jsx` (expression
position, restores the lookahead at the end) versus `parse_jsx_inner` (nested, must not).

### The landscape — what this buys, and what is still only hypothesis

Past the measured row, nothing below is measured. It is the hypothesis and the experiment.

| Surface | Today | With the lift widened | Status |
|---|---|---|---|
| JS / JSX / TSX | `lift_js`; JSX added 2026-10-02 | one lift, every web surface | **MEASURED** |
| WASM bytecode | `lift_wasm` is a stub (`lift.rs:1671`) | opcodes ARE the alphabet α — the file says so; the decoder follows the same pattern | OPEN — honestly labelled stub |
| Svelte / Vue / Solid templates | per-target emitters only | one template surface, lifted like JSX | HYPOTHESIS — lift a `.svelte` file, count `DomSet` writes against target-specific branches |
| Server-rendered HTML | `htmlfold`, separate | fold HTML into the same lift so a page is not two parsers | HYPOTHESIS — `detect_and_lift` already exists as the entry point |
| CSS | Panda-style atomic codegen | style as data on the existing write | HYPOTHESIS — the weakest row; CSS is not obviously a Term surface |
| **oxc / SWC / Rspack / Babel** | n/a | **DO NOT ADOPT.** Per-format parsers and per-target emitters are exactly the mechanism the lift removes. Adopting one re-creates LF-17 at larger scale. | **DECIDED, negative** |

That last row is the opposite of the obvious move and it is the load-bearing one. Babel, SWC, and
oxc are fast, well-tested implementations of *per-target translation* — the category Axiom II
deletes. The win is not "our compiler is faster than oxc". The win is that **there is no compiler,
no bundle graph, and nothing to keep fast**, and a new surface costs a grammar widening in one
hand-written parser instead of a new toolchain to adopt, pin, and re-benchmark forever.

**The ceiling is the runtime, not the compiler.** A `DomSet` is interpreted; a hot loop over the DOM
will not beat compiled JS. When a surface is compute-bound rather than structure-bound, the answer
here is the answer everywhere: do it once, closed-form, off the loop.

### Two wiring rules that are not optional, both learned 2026-10-02

- **LF-18 — a crate with a canonical home depends on the REMOTE.** `memoryfold`, a crate fetched
  from git, declared `kleis = { path = "/home/ctown/projects/kleis" }` with the comment *"both
  remotes are currently access-gated"*. Chained through `bedrock = { path = "../bedrock" }` (itself
  an orphaned worktree whose `.git` points into a `fold/.git` that does not exist) this produced a
  hard `Cargo.lock` package collision that blocked every build in the workspace, and made two
  unrelated bugs look like one. A path dep binds the build to one person's checkout and cannot be
  reproduced by anyone else or by CI. **Check `git rev-parse` on a directory before editing it** —
  `fold-memory/` is an orphaned worktree and nothing written there is ever recorded.
- **`fold-memory/AGENTS.md` and `docs/master-catalogue.md` are in that dead tree.** They are the
  best-written statement of Axiom II and the pipeline, and they are **not committable**. The
  live, tracked copy of the operative rules is this file.

## The ML rule — this is the one that keeps getting broken

Governed by `fold-worktrees/sparse-fft-arc/docs/ml-architecture-standard.md`. Three controls, in
the order agents break them:

- **FACE-2** — the lift MUST be a fixed type choice (the applicative alpha), **not a trained
  layer**. A trained lift is permitted only as a *named second lift* (the boost face), never the
  primary.
- **SEED-2** — no backprop, no autodiff, no VJP/adjoint chain. Training is the fold: accumulate the
  Gram, solve the ridge.
- **REG-4** — a new architecture must beat the reservoir baseline (random Fourier features +
  ridge). If the reservoir wins, the architecture is drag.

### The fold LEARNS — closed form is not frozen

Read this before the ban below, because agents keep collapsing the two and that collapse is what
produces the loop. **`FACE-2` forbids a *gradient*, not learning.** Its literal fail condition
(`fold-worktrees/sparse-fft-arc/docs/ml-architecture-standard.md:411`) is *"the primary lift is a
trained layer **with a
gradient**."* Fit the representation from the data's own geometry and you are inside the standard.

Measured, via `modelfold/src/spectral.rs` — the lift fitted in one pass, no gradients:

| | heldout MSE | source |
|---|---|---|
| spectral r=64 (learned, closed form) | **0.006085** | `ptyktos/drafts/image-restoration-fold/paper.md:158` — **`drafts/`** |
| random r=64 (genuinely fixed) | 0.006217 | same `drafts/` file |
| Torch-JEPA, SGD-trained | 0.006249 | `ptyktos/drafts/image-restoration-fold/paper.md:160` — **`drafts/`** |

**The measurement is a draft.** `grep -rn "0.006085" ~/projects` returns exactly one file, and it
is under `drafts/`. The generator code is real and in corpus (`spectral.rs`, `cone_fraction` at
:198); the run that produced these three numbers is not a committed result. "The closed form beats
the gradient-trained encoder" is therefore a **provisional** claim on one image-restoration
dataset, and it is the single most load-bearing sentence in this file. Promote the run out of
`drafts/` or downgrade the claim. Until then, do not cite it against a competitor.

The four steps below are about the *mechanism*, which is in corpus and is independent of whether
that run stands. **The learning is the eigenproblem, and it is four steps:** fold the coupling `C`
(`Coupling::fold`, a commutative monoid — streamable, mergeable, exactly reversible) → solve the
modes (`top_modes`, `cover ∘ deflate`, which is forward Euler on `dv/dt = Cv`, landing by
`affineLoop_stationary_phase` in `sanguine-build/proof/AffineLoopCollapse.lean` instead of running)
→ **keep only the modes with signal**
(`cone_fraction`; you get a variable per mode and you do not want them all — cut `r` where the cone
stops rising, and `1 − cone` is the part no rank-`r` encoder can reach) → read (`embed`) into the
ridge.

So a bad number has three real knobs: report the cone, raise `r`, or change **what is folded
against what** (the coupling order). "The lift is fixed, therefore ceiling" is not a finding.

### Pretrained and fine-tuned encoders are still not an available move

The ban is narrow and it is only about backprop. They are `AP-1 The Backprop Chain` and `AP-5 The
Model Zoo` at once. Settled, already measured — do not re-derive it:

> Fold OCR: a learned cross-moment encoder was built and run. It cut embedding MSE 3.4× on real
> OmniDocBench and moved CER **zero**. The lesson is *check which metric your "ceiling" was measured
> on* — not that learning the encoder is forbidden.

When the representation underperforms, the output is a **located boundary** (`VERF-6`: name the
module, the line, the reason) plus the cone that proves it. A break is the measurement. Report it
naked, reseed, continue — `song/AGENTS.md`: *instance שנפל → נזרק+נולד-מחדש, ¬מתוקן* (a fallen
instance is thrown away and reborn, not repaired).

## The anti-loop rule

`song/AGENTS.md:49` lists `↻` first among the beasts:

```
獸 { ↻ · brute · hedge · — · 飾 · overclaim-בלי-number } → ∅∅
```

The repeat *is* the beast. In one session:

1. **A class of solution that failed once MUST NOT be re-proposed.** Write the failure down with
   its number, then pick a different class. Proposing "pretrained encoder" a second time after it
   failed is the loop, whatever the wrapper is called.
2. **Three failed attempts on one problem ends the attempts.** Stop and report the boundary. Do not
   open a fourth. That is the rule the fourth attempt breaks.
3. **Run the cone fraction diagnostic first** (`REG-3`, `modelfold::spectral::cone_fraction`, real
   at `modelfold/src/spectral.rs:198`). A flat spectrum means the dataset has no learnable
   structure — say so and stop. One whole plateau class turned out to be exactly that. Run it
   *before* optimizing, not after a dozen attempts.
4. **Every claim carries three columns** (`REG-1`): quality, speed, and the baseline on the same
   held-out data. A proposal with no number is not a proposal.

## Rungs — the proof corpus, then the rungs below

`song/AGENTS.md` names the object and its cut: `x = B/U`, pure Lean with no Mathlib, no Batteries,
no `sorry`, no `admit`, no `axiom`, no `native_decide`. `tim/apeiron/AGENTS.md` names the method
for everything written in Rust that claims to be proved: an Arc Block before the edit, the eleven
obligations, a mutation control that must turn the gate red, and a closed axiom cone of
`{propext, Classical.choice, Quot.sound}`.

Read both before proposing a mechanism. An agent's job is to find which rung the work is on and
**stand on the ones below, never re-derive them**.

## A claim is a command and its output, not a sentence

A named command that ran, whose output was read. A path that resolves. A theorem with a name and a
`file:line`. If a number has no command behind it, it is not a measurement and it does not go in
the next sentence. This is `REG-1` and it is also apeiron obligation 10.

Before writing a new model: check `modelfold/` for the primitive, the proof corpus for the law, and
`fold-memory/docs/MODELFOLD-VISION.md`, `modelfold/bench_results/` and
`modelfold/evals/` for what has already been measured. The law is
subtraction — when it seems you need a new mechanism, find the face that already does it
(`song/AGENTS.md`: החוק = חיסור).

## The STORAGE RULE (MIG-4/MIG-1) — this one was violated 2026-09-29, learn it before you repeat it

**New storage code MUST live in `sangdb` (the store) or `lorelake` (the lake). A crate MUST NOT
re-create a sangdb or lorelake shape.** This is `fold-worktrees/sparse-fft-arc/docs/rust-implementation-spec.md` MIG-4 (mandatory,
"no new shell") — the telemetry wire adapter in sangdb-bench hand-wired a `HashMap`-of-`Vec`s
store next to the real `Lorelake` and it was caught by the human, not by any of us reading the
spec. Do not be the next one.

- **Before ANY persistence/state code**: grep sangdb for the face. The five faces — row/column/
  posting/vector/edge — plus `Lorelake` (`commit_indexed` with `IndexInput::time` zone maps,
  `append_indexed`, `artifact`, `seal_to_dir`/`load_from_dir`) already do: KV, GROUP BY, BM25
  search, ANN, ACL, version-chunked durable storage. `PostingIndex`, `Log`, `ChunkStore`,
  `PartitionedColumn` are real; use them.
- **A `HashMap`/`Vec` as primary state in a server is a MIG-1/MIG-4 violation**, not a prototype.
  In-memory serving caches over a durable sangdb substrate are fine; a parallel store is not.
- **Durability claims require a SIGKILL test through the real store.** "ACK=durable" measured
  against an in-memory HashMap is a false claim (it happened; RESULTS.md had to be corrected).
- Entry points: `sangdb` lib.rs (faces map at the top), `Lorelake::commit_indexed/append_indexed/
  artifact/seal_to_dir/load_from_dir`, `EmbeddedSangDb`/`RemoteSangDb` clients.
- The bench-shaped home for storage-adjacent harness code is `sangdb-bench/crates/*`, which
  path-deps the real sangdb — not a fresh store.
- **Enforcement** (all landed 2026-09-30): `ptyktos-gate.ts` write-path check (agent harness),
  `sangdb-bench/governance/bin/substrate-storage-check` (CI / caretakerd prtriage job — wire it
  into the PR gate), and the incident record `incidents/MIG4-HAND-WIRED-TELEMETRY-STORE-2026-09-29.md`.
  When adding a NEW plane's rule (networking→transport, policy→telos, extraction→webfold,
  docs→superdocuments...), add it to THIS file the same way: the rule, the spec control ID, the
  enforcement hook, and the incident that justifies it.

**Python is glue only** (`SERVE-2`). Inference and training are Rust on `modelfold`. A Python file
that imports torch and runs a forward pass is the canonical failure this workspace already paid
for.

## Never write to `/tmp` — scratch goes under `~/projects`

**`/tmp` is off limits.** Every scratch file, clone, render output, campaign directory and
throwaway script belongs under `~/projects`:

| need | use |
|---|---|
| throwaway scratch, render output, campaign results | `~/projects/.agent-work/scratch/<task>/` |
| a clone of someone else's repo you need to build against | a real checkout under `~/projects/` |
| anything derived from a secret | nowhere on disk — a pipe, an env var, or the encrypted vault |

This is not tidiness. On 2026-10-03 a session put **secrets in `/tmp`**: a generated Logto client
secret, a minted management token, a script with a database password inline, and decrypted vault
values. `/tmp` is world-readable, survives no cleanup, gets swept by unrelated tools, and shows up
in `ls /tmp` for every user on the box. It also cost a 25-minute detour once, because a clone
placed there vanished mid-task.

If you catch yourself writing a path beginning `/tmp/`, stop and move it under `~/projects`.
Cleaning up afterwards is not the same as never writing it there.

## Build discipline — run, don't wait

**Do NOT check for other build processes before building.** Run the build directly. Standing rule:

1. Just run `cargo build` / `cargo test` when needed. The `rtk` wrapper handles its own locking;
   the cold-link is what it is. A second build racing the first is cargo's problem, not yours to
   pre-flight.
2. If the sandbox target dir is in use (`/home/ctown/projects/.agent-work/cargo-target/`), do not
   pre-check `mtime` of the binary before building. Build, then look at what landed.
3. Never gate a build on a `ps aux | grep cargo` check. The `cargo` process is the lock; you do
   not need to inspect the lock to use it.
4. Do not verify the binary timestamp moved after a build. If the build's exit code is 0, treat
   that as the result. Staring at `date -r` to confirm a build ran is theatre, not verification.


## The hypervisor rule — violated 2026-10-03/04, learn it before you repeat it

On 2026-10-03 a session installed **Docker and two application stacks directly on the Proxmox
host `twnhost2` (`10.0.101.3`)**, then removed them after establishing what that host was. The
removal was incomplete — NodeSource Node 22 and a global zero-cache were left behind, and an
unrelated `/opt/msp-portal-src` went missing during the window. The cost was a full day.

**A Proxmox host is an infrastructure host, not an application host.**

1. **Never install or run Docker on a Proxmox host.** Not for a test, not "just to try it",
   not because the deploy script assumes it. If a workload needs containers, it needs a guest.
2. **Never place an application service on `10.0.101.0/29`.** That is the hypervisor management
   network: `twnhost1` .2, `twnhost2` .3, `twnhost3` .4. Nothing user-facing goes there.
3. **Service workloads go on a tenant VLAN, reached over the internal network** — not by
   exposing public SSH. Candidate service segments, from `ai-gateway/tcofold/data/fleet.md`:
   `GlobalSOC` 10.0.3.0/28 · `paasnwk` 10.0.61.0/24 · `twnprod` 10.0.63.0/24 ·
   **`twndev` 10.0.64.0/24** · `stark` 10.0.102.0/24 · `twnmini` 10.0.103.0/27.

### The working example

`agent-bench` — agno + xyne-spaces, LXC 9101 on **twndev 10.0.64.20**, Alpine 3.20.10 with
Docker *inside* the LXC. `agent-platform-deploy/README.md` maps every constraint to the measured
failure that forced it. Four facts there are not obvious and cost real time to find:

- **`pct create` needs `--unprivileged 0` on this host.** Rootfs extraction runs via
  `lxc-usernsexec` as uid 100000, and host-root is unmapped in that userns, so it cannot write
  the rootfs directory *even at mode 777*. The symptom is `tar: ... Permission denied`, which
  reads as a permissions problem and is not one.
- **No Alpine image is obtainable here.** `pveam` has no repos configured, the cache holds only
  `debian-13-standard`, every Alpine cloud qcow2 404s on GET, and `download.proxmox.com/images/aplin/`
  is unreachable. `alpine-minirootfs` from `dl-cdn` downloads fine and `pct create` takes a URL.
- **Nothing in a compose file may use `build:`.** `runc` in a nested LXC cannot apply
  capabilities, so every container needs `privileged: true` — and `docker build` has no way to
  ask for it.
- **If `pct exec` returns nothing, check the container's memory ceiling first.** It reads as a
  hang and is not one; a wedged `pct exec` from memory exhaustion cost an afternoon.

The generalisable failure, and it is the same one as everywhere else in this file: **the artifact
usually documents itself, and diagnosing around it is what costs the time.** Read the compose
file, the `package.json` scripts, the route mount, the schema — before theorising about what
broke.

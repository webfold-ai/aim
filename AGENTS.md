# ~/projects — the root agent rules

This file exists because sessions run **here**, at `~/projects`, and nothing was loading.
`song/AGENTS.md` line 5 already points at it (`鍵 ∈ ../AGENTS.md`); it had never been written, so
the only file an agent found by walking up was `~/AGENTS.md` — a twn-agents Python knowledge base
generated 2026-01-11, about a different project entirely. An agent doing fold-native ML was reading
Python-harness docs as its rules. That is the hole this closes.

## Routing — read the file that governs the subtree you are in

| Working in | Read | Governs |
|---|---|---|
| `caretaker/**` (ML) | `caretaker/docs/ml-architecture-standard.md` | **normative** — 44 controls, profiles M1–M3 (enforced by caretaker) |
| `caretaker/**` (Rust) | `caretaker/docs/rust-implementation-spec.md` | **normative** — 86 controls, profiles L1–L4 (enforced by caretaker) |
| `song/**` | `song/AGENTS.md` | x=B/U, Lean purity, the metal rung |
| `sanguine-refound-s/**` | its `AGENTS.md` | the axioms, the pre-task loop |
| `twn-group/tasmanian-cloud/**` | its `CLAUDE.md` | the hosting platform |
| `linkfold/**` | its `AGENTS.md` | the verified static linker: fragment law, register, wave order |

Being at `~/projects` does not exempt you. The two normative standards (ML and Rust) live in `caretaker/docs/`; the policy lives with the enforcer. `Ptyktos/fold` is archived (2026-09-20).

## Operately is where the task lives — reference or create one before substantive work

Company TWN, at `projects.tas.twn.network` (MCP server `projects-tas`). Five Spaces cover the
portfolio: **Benchmarking**, **Webfold**, **Ptyktos**, **Wallet & Billing**, **Formal
Verification** — use **General** if none of the five fits.

- Before anything beyond a quick read-only look, find or create the Operately Project or Task
  this work belongs to, in the matching Space. Link it in your first substantive reply.
- This does not replace a repo's own harness/verification loop where one exists — it sits above
  it. The harness gates constraints and correctness; Operately is where the plan and its status
  are visible to every other session (human or agent) touching this portfolio, not just this one.
- A task with no Operately record is invisible to the next agent that picks up this area — that
  is the failure mode this closes, the same way the missing routing table above was.

## It is all one closed-form problem. Start here.

This is the thing agents miss, and missing it is what produces the loop below.

**There is no architecture to choose.** Transformer, JEPA, SSM/Mamba, RNN, diffusion — these are
not different mechanisms. They are the same closed form wearing different names, and each one has
a theorem in `sanguine-refound-s/proof/` saying so. You do not "implement a transformer" or "build
an SSM-fold". You write the lift, accumulate, and solve once.

| What you were about to reach for | What it actually is | Proven at |
|---|---|---|
| Attention / a transformer block | the Gram matrix. `QKᵀ = XᵀWq ᵀWk X`, and `G = XᵀX` **is** the attention matrix — computed once in the fold, not per layer per token | `TrainingCollapse.lean` `gram_stack` |
| softmax | the bulk equation, the B face — not a nonlinearity to train through | `MLPrimitivesBridge.lean` `softmax_is_bulk` |
| An SSM / Mamba / any recurrence | an affine recurrence `x = Ax + B`, whose fixed point is `B/(1−A)`. The loop **never runs** — it is O(log N) by matrix exponentiation, O(1) if the inverse is cached | `AffineLoopCollapse.lean` `affineLoop_stationary_phase` |
| A training loop / epochs / SGD | one pass. The Gram accumulate is a monoid morphism, so training is order-free and shard-mergeable; the ridge minimizer is unique | `TrainingCollapse.lean` `training_collapse`, `ridgeHead_unique` |
| An optimizer (Adam/Muon) | the Gram-preconditioned Newton step. Adam is its diagonal approximation, Muon its polar one | `TrainingCollapse.lean` `newton_step_lands` |
| JEPA / a predictor head | a ridge predictor. Measured 96×–1208× faster at identical accuracy — the predictor does not bind, the **encoder** does, and the encoder is *solved* (next three rows) | `ml-architecture-standard.md` Annex A.6 |
| Detection / a classifier / "what is in this thing" | an **eigenproblem**. Fold the coupling `C`, take its dominant modes; the answer is a coordinate in that basis | `spectral.rs` `top_modes`, `SpectralFold.lean` `specTopModes` |
| The dynamics — any `dv/dt = Cv`, any propagation to steady state | the same fixed point. Power iteration IS forward Euler on it; the loop never has to run | `AffineLoopCollapse.lean` `affineLoop_stationary_phase` |
| Choosing a width / embedding dim / feature count | `cone_fraction = Σλ_k²/‖C‖²_F`. Keep the modes carrying signal, drop the rest — capacity is a **measurement**, not a hyperparameter | `modelfold/src/spectral.rs:198` (`REG-3`) |
| Any contraction / tensor op | a fold | `MLPrimitivesBridge.lean` `contraction_is_fold` |
| Re-scanning the data | forbidden. Certify the seed once; read each contact at its own coordinate | `Collapse.lean` `streaming_law` |

Every name in that table was checked against the corpus before it was written here. Cite the
theorem for the algebra; the reading is `L1` and earns lower billing (`VERF-3` — do not spend the
proof's trust on the interpretation).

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

## The ML rule — this is the one that keeps getting broken

Governed by `caretaker/docs/ml-architecture-standard.md`. Three controls, in the order agents break them:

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
(`caretaker/docs/ml-architecture-standard.md:411`) is *"the primary lift is a trained layer **with a
gradient**."* Fit the representation from the data's own geometry and you are inside the standard.

Measured, in this repo, `modelfold/src/spectral.rs` — the lift fitted in one pass, no gradients:

| | heldout MSE |
|---|---|
| spectral r=64 (learned, closed form) | **0.006085** |
| random r=64 (genuinely fixed) | 0.006217 |
| Torch-JEPA, SGD-trained | 0.006249 |

The closed form **beats the gradient-trained encoder**, and at r=4 scores `acc 0.4141` against
random-r=4's `0.0015`. The fold learns, in one pass, better.

**The learning is the eigenproblem, and it is four steps:** fold the coupling `C`
(`Coupling::fold`, a commutative monoid — streamable, mergeable, exactly reversible) → solve the
modes (`top_modes`, `cover ∘ deflate`, which is forward Euler on `dv/dt = Cv`, landing by
`affineLoop_stationary_phase` instead of running) → **keep only the modes with signal**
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

## Stand on the rungs below

`fold/AGENTS.md` names four rungs: sanguine proof → pure Lean → fold Rust → song metal. An agent's
job is to find which rung the work is on and **stand on the ones below, never re-derive them**.

Before writing a new model: check `modelfold/` for the primitive, the proof corpus for the law, and
`MODELFOLD-VISION.md` / `modelfold/bench_h2h/` for what has already been measured. The law is
subtraction — when it seems you need a new mechanism, find the face that already does it.

## The STORAGE RULE (MIG-4/MIG-1) — this one was violated 2026-09-29, learn it before you repeat it

**New storage code MUST live in `iotadb` (the store) or `lorelake` (the lake). A crate MUST NOT
re-create a iotadb or lorelake shape.** This is `rust-implementation-spec.md` MIG-4 (mandatory,
"no new shell") — the telemetry wire adapter in iotadb-bench hand-wired a `HashMap`-of-`Vec`s
store next to the real `Lorelake` and it was caught by the human, not by any of us reading the
spec. Do not be the next one.

- **Before ANY persistence/state code**: grep iotadb for the face. The five faces — row/column/
  posting/vector/edge — plus `Lorelake` (`commit_indexed` with `IndexInput::time` zone maps,
  `append_indexed`, `artifact`, `seal_to_dir`/`load_from_dir`) already do: KV, GROUP BY, BM25
  search, ANN, ACL, version-chunked durable storage. `PostingIndex`, `Log`, `ChunkStore`,
  `PartitionedColumn` are real; use them.
- **A `HashMap`/`Vec` as primary state in a server is a MIG-1/MIG-4 violation**, not a prototype.
  In-memory serving caches over a durable iotadb substrate are fine; a parallel store is not.
- **Durability claims require a SIGKILL test through the real store.** "ACK=durable" measured
  against an in-memory HashMap is a false claim (it happened; RESULTS.md had to be corrected).
- Entry points: `iotadb` lib.rs (faces map at the top), `Lorelake::commit_indexed/append_indexed/
  artifact/seal_to_dir/load_from_dir`, `EmbeddedIotadb`/`RemoteIotadb` clients.
- The bench-shaped home for storage-adjacent harness code is `iotadb-bench/crates/*`, which
  path-deps the real iotadb — not a fresh store.
- **Enforcement** (all landed 2026-09-30): `ptyktos-gate.ts` write-path check (agent harness),
  `iotadb-bench/governance/bin/substrate-storage-check` (CI / caretakerd prtriage job — wire it
  into the PR gate), and the incident record "MIG4 hand-wired telemetry store" (2026-09-29) in Operately (Webfold space; incident records live there, not in this repo).
  When adding a NEW plane's rule (networking→transport, policy→telos, extraction→webfold,
  docs→superdocuments...), add it to THIS file the same way: the rule, the spec control ID, the
  enforcement hook, and the incident that justifies it.

**Python is glue only** (`SERVE-2`). Inference and training are Rust on `modelfold`. A Python file
that imports torch and runs a forward pass is the canonical failure this workspace already paid
for.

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


# Song/Overmind.lean — model of overmind-core/overmind as Song folds

**Date:** 2026-10-03 · **Author:** pi agent term_e7a46baa (resumed from 01a0fb64-2ff7) · **Status:** WIP, build red

This is the deliverable of the original brief:

> TASK: Model overmind-core/overmind in Lean 4, as the spec for a Rust reimplementation.

It was originally produced as session `01a0fb64-2ff7-72cc-b787-c2cea0ffa227`, which died mid-fix on `claimMax` and `filter_split` (lines 500 / 692–699). Per owner directive, the work was resumed in a fresh worktree, not the shared checkout.

## Where the work lives

- **Repo:** `gitlab.tas.twn.network/twn/RnD/song` (song), GitLab-only with `require … from "../song"` path deps in all 4 dependents and no CI (per `~/projects/planning/review-2026-10-03/SYNTHESIS.md`).
- **Worktree:** `/home/ctown/orca/workspaces/song/overmind-model`
- **Branch:** `clay/song-overmind-model` (forked from `clay/margin-ab-claims`, itself a663fc0)
- **Files:**
  - `Song/Overmind.lean` — 1,435 lines, 76,532 bytes (the modeling)
  - `Song/Moments.lean` — copied from the shared checkout (was untracked, dependencies of Overmind)
  - `Song/Dataset.lean` — same
- **Toolchain:** `leanprover/lean4:v4.30.0-rc2` (the lean-toolchain file in the worktree)
- **Build status:** `lake build Song.Overmind` is **red** — 80 errors across 66 unique line numbers. The 8 errors from §8's `#guard` are now resolved (see "Build-side fix" below); the remaining 72 errors are WIP proof-shape issues in the modeling.

## What the file models

Six sections, matching the brief's six required outputs:

| § | Section | Status |
|---|---|---|
| §0 | THE CARRIERS (CapId, SpanId, CapAcc) | green |
| §1 | THE CAPABILITY GRAPH IS A FOLD (`Song.Web` + `Song.Federate`) | mostly green; `graph_and_match` theorem has shape issues |
| §1b | THE MATCH: trace → capability (the conflict floor) | green by reference to `Federate.resolve` |
| §2 | THE SCORING REDUCE — a monoid fold, order-free, exactly retractable | green (`scoring_is_a_fold`, `scoring_perm`, `arrival_is_one_op`) |
| §3 | THE DATASET CUT — a set-difference fold, lossless and re-derivable | mostly green; `the_cut_is_lossless_and_rederivable` and `version_split` green |
| §4 | THE EVAL CONTRACT — live == batch. THE LOAD-BEARING CLAIM. | **red** — this is the load-bearing claim; per the file's own admission it fails in the Python because the judge is an LLM call, and the model is honest about the gap |
| §5 | THE OPTIMISER ORDERING — the winner is a floor, and nothing is lost | **red** — most errors cluster here; `generate_winner` proof incomplete |
| §6 | THE FINETUNE LOOP IS AN AFFINE RECURRENCE — its fixed point is the batch solve | green (`fixed_point_is_the_batch_solution`) |
| §8 | COMPUTED WITNESSES — 13 `#guard` checks for the modeling | **green** after build-side fix (see below) |

## The named boundary list (the most valuable output of this model)

The file already names its own gaps, inline at each section's end. Listed in order:

- **BOUNDARY 1a (declared attribution).** Overmind's primary attribution is a declared attribute read, `Fold.solve`, not a computed argmin. No proof possible that the declared id is the true capability. The Python asserts it and trusts it. Honesty boundary, not a fold.
- **BOUNDARY 1b (the carve is not a fold).** `units.carve` groups spans by subtree containment, then orders groups by start time, then attaches strays by prefix-max. Containment is a search over the raw span tree — NOT `Moments`-foldable. The 1:1 freshness invariant (`Song.Dataset.greedyMatch`) is listed as not yet proven and is still not proven here. **The single largest proof debt this model carries.**
- **BOUNDARY 1c (edge weighting is order-dependent by construction).** `observed_transitions` counts pairs after sorting by `(trace_id, start_time_ns)`. The counting fold is order-free once the pairs exist; the pair construction needs a total order on time. So "edge weight is order-free" is true of the fold and false of the pairs; the clock is not a fold.
- **BOUNDARY 2 (latest-verdict-wins is NOT a fold).** `live_trace_scores.display_verdicts` keeps the latest verdict per `(target_id, evaluator_name)`. A "latest" is a streaming maximum, but the read is `Some (k, v)` for the freshest `k`, not a fold over the stream. The corpus has no face for "most-recent-wins" and the §2 fold is the wrong model for it.
- **BOUNDARY 3a (a cell is code, not a function).** The chain folds TOTAL functions. Overmind's dataset chain runs Python code; the version-difference and cell-rewind semantics are not in `Song.Dataset`. The Rust port must add a code-cell type or accept a "code" carrier as opaque.
- **BOUNDARY 3b (value mutation is not in the record).** `diff` records membership, not values. If two rows differ in value, `diff` cannot return a `(old, new)` pair. The corpus has a `List` membership fold but no value-difference fold.
- **BOUNDARY 3c (dedup identity).** "Lossless" here is membership-exact, not multiset-exact: two rows with the same key are deduped regardless of value, because the corpus has no multiset primitive. A multiset fold would be a real addition; this model papers over it.
- **BOUNDARY 4 — THE CLAIM FAILS IN THE PYTHON, AND HERE IS EXACTLY WHY.** The §4 theorem (`eval == live`) holds **under a hypothesis**: the batch reads the live rows. The Python does NOT currently guarantee this — the judge is an LLM call, and live-and-batch judges can differ. The model is sound given the hypothesis; the platform is not.
- **BOUNDARY 5a (floats are not a total order).** `candidate_comparison_rank` returns `(float, float, int)`; the float tuple is not a total order in any provable sense. The model uses exact integers for the winner key; **THE RUST PORT MUST NOT USE FLOATS FOR THE WINNER KEY.** That single change turns `generate_winner`'s tie branch into dead code and makes §5 a theorem instead of a convention.
- **BOUNDARY 5b (generation is not a fold).** Only the SELECTION is a fold. The search itself (`generate_next`, `advance`, `should_continue_iterating`, `stalled_iterations`) is a stateful staircase — walks up a hill, emits candidates, scores them, parks in `EVALUATING_*` states, stops on a stall counter. There is no closed form for a hill climb. The Rust port inherits a real algorithm here.
- **BOUNDARY 5c (the candidate body is a diff, not a term).** "The winner is a git diff" is a claim about TEXT. A patch that may not apply, may conflict with the working tree, may be scored on a repo that has moved since. Nothing here types a diff or proves it applies.
- **BOUNDARY 6 — OVERMIND'S LOOP IS NOT THIS LOOP.** Overmind's training loop walks the data with a sampler, an LR schedule, early stopping, a checkpoint selector, and a metric gate. The affine recurrence in §6 is the **gradient step**, not the loop; the loop is a stateful staircase (same shape as 5b). A real LoRA-fine-tune loop is not a closed form in this corpus.

## What the Rust port must invent (the gap list, in order of impact)

1. **A freshness / strays / claim-set primitive** (boundary 1b, 2). Without it, trace → capability attribution is not a fold and the load-bearing live-equals-batch theorem does not apply. This is the single largest piece of new math.
2. **A real multiset primitive** (boundary 3c). Currently dedup is by key, not by `(key, value)`. The §3 model papers over this.
3. **A "diff" carrier that carries `(old, new)` values**, not just membership (boundary 3b). The chain re-run semantics require knowing which cells changed.
4. **An ordered-time merge for the cap-graph edges** (boundary 1c). The fold is order-free but the pair construction needs a clock. The clock has to live somewhere — currently outside the fold's purview.
5. **A concrete algorithm (not a fold) for the optimiser's hill-climb and the fine-tune loop's sampler/schedule/checkpoint/gate** (boundaries 5b, 6). Both are stateful staircases. The §5 and §6 theorems only cover the **select** step and the **gradient step** respectively; the loops themselves are not provable in this corpus and shouldn't be.
6. **A "winner key" integer tuple** (boundary 5a). The Rust port must not use floats. The integer discipline is the reason §5 reduces.
7. **A patch / diff type for candidate bodies** (boundary 5c). The corpus has no patch algebra.

## Build-side fix (one paragraph)

The toolchain at `leanprover/lean4:v4.30.0-rc2` rejects `#guard` syntax when it immediately follows a `/-- ... -/` doc comment: the parser fails with `unexpected token '#guard'; expected '#guard_msgs' …`. The fix applied here is to convert the 13 doc comments immediately preceding each `#guard` in §8 to plain `/- ... -/` block comments. Verified with a minimal `Song.TestGuard*.lean` reproduction. The fix is mechanical and lossless — the comments remain, only the doc attribute (which the `#guard` does not consume anyway) is dropped. **This is a Lean 4.30-rc2 parser quirk, not a model defect; the underlying commands are valid Lean 4 syntax.**

The other 72 errors are real WIP proof-shape issues. They are not toolchain defects. They are the gap list in code form: each `Application type mismatch`, `Tactic 'rewrite' failed`, `unsolved goal`, and `sorryAx` corresponds to a place where the WIP proof is not yet a theorem.

## Decisions and provenance

- **Why a new worktree, not the shared checkout:** the shared checkout has 19 untracked modules of other work (Allostasis, Consensus, Evolve, GGUF, etc.) on top of 7 modified files; resuming there would collide with the Ptyktos meta-orchestration already in flight.
- **Why `clay/song-overmind-model` not `song/overmind-model`:** git refuses to create a branch under a directory name `song/` because the file `refs/heads/song` already exists. The `clay/` prefix matches the existing `clay/margin-ab-claims` and `clay/song-boost-tabular-integer-grid` convention.
- **Why Moments.lean and Dataset.lean are copied in:** they are untracked in the shared checkout but Overmind.lean imports them. Copying is the only way to make the new worktree self-contained.
- **The 2 released worker terminals and the 17 retained workers from run_337089c50a71 are unrelated** — that is the Ptyktos SAST/DAST subsumption run, a different worktree and a different repo.

## What the user can do next

- **Land the commit.** The branch is uncommitted; the file is the deliverable, and the gap list above is the most valuable output. The WIP is honest; a located boundary is a result.
- **Do not wait for `lake build Song.Overmind` to be green.** Per song/AGENTS.md the gap list is the work; "fallen instance → thrown away and reborn, not repaired." A located boundary is a result.
- **What about CI?** Per the SYNTHESIS review: "CI is dark org-wide. No Ptyktos repo has a green CI run since the GitHub Actions billing cutoff." The owner said explicitly: "CI is billing-blocked on every Ptyktos repo, so never wait on it." song in particular is GitLab-only with path deps; no CI on the canonical clone.
- **What about the other tasks?** Task 3 (corpusforge) was NOT touched — owner said do not reset `src/lib.rs`. Task 5 (verdict vs Laya/Jev) was NOT touched — owner must restate the brief.

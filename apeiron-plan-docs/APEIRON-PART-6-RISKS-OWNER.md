# Part 6 draft — risks + owner decisions

## 6. Risks and owner decisions

### 6.1 Risks (what could make this a distraction)

**R1: apeiron maturity.** The Cell<i64>, Sigma, channels() primitives are REAL (apeiron/src/cell.rs:1-120) but the SafeTableRefinement is CAPACITY-4 only. The broader Table is not extracted. Risk: the substrate is not as mature as the plan assumes; the cell codec may hit Packed/Coord derive bugs noted in memoryfold worktrees. Mitigation: Stage A (cheapest experiment first) kills the cell codec early if the theory does not hold.

**R2: Packed/Coord derive bugs.** The memoryfold landscape (w49-work) notes Packed/Coord derive bugs. Risk: the cell codec's dual-lane layout may trip a derive bug that costs weeks. Mitigation: the single-lane negative control in Stage A isolates layout overhead from SIMD wins; if the single-lane cell is slower than LXS3, the derive is the cost.

**R3: Aeneas no-float.** BM25 uses floats; Aeneas has no float support. Risk: the whole-engine refinement (Stage E) cannot extract the BM25 scorer, only the integer index. Mitigation: the plan already accepts this; the refinement theorem is about the index, not the scorer. The scorer stays unverified or moves to integer quantisation (Lucene impacts path).

**R4: Proof-maintenance cost.** Every optimised kernel change breaks the refinement proof. Risk: the proof becomes a tax that slows iteration. Mitigation: keep a small reference implementation in proof/corpus/reference/ that is the algebra's spec; let the engine diverge; the refinement theorem is `engine refines reference`, not `engine refines algebra`. Differential testing (10k random lists, same top-k) is the secondary safety net.

**R5: The 13-20x gap is not representation.** The measured gap is HashMap + missing block-max + cold avgdl. Risk: the owner expects the cell codec to close the gap; it will not (it contributes 1-3 us of a 200 us gap). Mitigation: Part 2 is explicit; Stage B (HashMap swap) and Stage C (block-max) are the real wins.

**R6: Competitor catch-up.** Tantivy and Lucene are actively developed. Risk: by the time the apeiron engine reaches parity, tantivy has moved ahead. Mitigation: the apeiron engine's differentiator is not raw speed at 100k docs (where tantivy wins); it is (a) proofs, (b) shard-merge dedup at 10B+ docs, (c) the substrate integration (hashtrinity, song, iotaDB). If none of those matter for the owner's use case, the honest answer is to adopt tantivy.

**R7: Anti-loop violation.** A solution class that failed is never re-proposed. The cell codec is a new layout, but if Stage A fails (no 1.5x win), the cell codec is a failed solution class; do not re-propose it with a different SIMD width or a different interleave. Three failures end the attempts.

**R8: Cross-rung editing.** The repo AGENTS.md rules about editing another rung's core are strict. Risk: a planner or implementer edits song's PostingIndex.lean to make the engine's proof easier, violating the rung boundary. Mitigation: the proof work is additive (new files in apeiron-proof/corpus), not edits to song's core.

### 6.2 Owner decisions

Each decision has a recommendation and the evidence for it.

**D1: Is the cell codec a performance story or a proof-carrier?**
Recommendation: decide after Stage A. If dual-lane cell beats LXS3 by ≥ 1.5x, it is a performance story. If not, it is a proof-carrier (the T4b_cell_carried theorem still holds; the codec is just not faster). Evidence: Part 2 §2.3(a) and §2.4(a); Stage A gate.

**D2: Do we build block-max pruning or adopt tantivy's?**
Recommendation: build our own (Stage C). Tantivy's block-max is tightly coupled to its bitpack format; porting it is harder than writing a fresh one against the LXS3 block layout. Evidence: Part 1 §1.4.3; Part 2 §2.1; tantivy's block-max is ~300 lines.

**D3: Integer-quantised BM25 (Lucene impacts) or float BM25 with a song Float3 model?**
Recommendation: integer-quantised. Aeneas cannot extract floats; the integer path is the only one that lands in the verified zone. Evidence: Part 1 §1.7; Part 4 §4.2 T_score_quant.

**D4: Do we pursue the whole-engine refinement (Stage E) now or after the engine stabilises?**
Recommendation: after Stages A-D. The engine's Rust source will change during optimisation; refining a moving target doubles the proof cost. Evidence: Part 4 §4.5 (cost of keeping proofs in sync).

**D5: Do we build the BLAKE3 dedup index (Stage F) before we have a 10B-doc workload?**
Recommendation: no. The dedup win is workload-dependent; without a real fleet of replicated TOCs, the synthetic measurement is a wish. Build it when the first 1B-doc shard lands. Evidence: Part 2 §2.3(d); Stage F kill criterion.

**D6: Do we adopt tantivy as the tier-A engine and relegate the apeiron engine to the proof layer?**
Recommendation: not yet. The apeiron engine has not been given the chance to run Stages B and C (the cheap implementation fixes). If after Stage C the engine is still > 5x slower than tantivy at equal quality, revisit. Evidence: Part 2 §2.6; the 13-20x gap is implementation not representation.

**D7: Which project gets the implementation tasks?**
Recommendation: corpus-and-derived-state for the codec/layout work (Stages A, D, F), serving-web-scale-index for the block-max and hashtable work (Stages B, C), iotalake-full-proof for the refinement and Lean work (Stage E). Evidence: the project descriptions match this split.

## Cross-refs

- Part 1: CgSKAMX4VYPD7i3IIb4mTX
- Part 2: 49Wjoq9TIQi25ASBH3zW2
- Part 3: ERo8UFswQlPCZ4nj9RlzQh
- Part 4: CEtsX5AldtxrBOqpM31IxO
- Part 5: <to be created>

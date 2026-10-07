# Part 5 draft — staged plan

## 5. Staged plan with gates

Ordering principle: cheapest experiment first. Each stage has a named gate with three columns (quality, speed, baseline on the SAME data), a negative control that goes red, dependencies, and a do-not-touch list. Kill criteria are explicit; the owner decides at each decision point whether to continue.

### Stage A: Codec microbenchmark (H1, H8) — cheapest, kills the most

**What**: 200-line Rust microbenchmark comparing LXS3 bitpack vs cell-codec-single-lane vs cell-codec-dual-lane on the same 1M ascending posting lists, warm cache, decode-only.

**Gate**:
- quality: decode output is bit-identical across all three codecs (same doc-ids, same order)
- speed: dual-lane cell ≥ 1.5x LXS3 bitpack throughput (≥ 10.5 GB/s vs 7 GB/s)
- baseline: LXS3 bitpack at 7 GB/s (G2B1_REPORT.md, measured on the box)

**Negative control**: single-lane cell must be ≥ LXS3 bitpack speed; if slower, the cell layout has overhead not a SIMD win.

**Kill criterion**: if dual-lane cell does not beat LXS3 by 1.5x, H8 is true (algebraic layout adds no speed; value is proofs only). Remove cell codec from plan; keep LXS3 + all proofs.

**Dependencies**: none.

**Do not touch**: the existing LXS3 reader in sangdb/src/lib.rs; the g2b1 lexbench harness.

**Decision point**: owner decides whether the cell codec survives as a performance story or is kept only as a proof-carrier.

### Stage B: Hash-table swap (H2)

**What**: replace std::collections::HashMap<u64, f32> with hashtrinity::Table<u64, f32> in the BM25 hot path (Bm25Searcher::search).

**Gate**:
- quality: TOP_10 results are identical before and after the swap (same docs, same order)
- speed: BM25 hot path reduced by ≥ 50 us at p50 (from 100-150 us to 50-100 us)
- baseline: g2b1 Bm25Searcher with HashMap, TOP_10 p50 236 us on the 100k wiki slice

**Negative control**: hashtrinity::Table with 0 entries must be faster than HashMap with 0 entries; if not, the cost is Table construction not lookup.

**Kill criterion**: if hashtrinity is not ≥ 2x faster than HashMap on this path, the substrate prediction is wrong; fall back to a tuned HashMap or hashbrown.

**Dependencies**: none.

**Do not touch**: the BM25 formula (idf, saturation); the LXS3 segment layout; the query parser.

### Stage C: Block-max pruning (H3)

**What**: add per-block-max-impact column to LXS3 segment; wire a top-k that upper-bounds each block; prove T_block_max_sound.

**Gate**:
- quality: T_block_max_sound proved in Lean (~120 lines); top-k is identical to brute-force top-k on 10k random queries
- speed: TOP_10 p50 ≤ 70 us (3x reduction from 236 us)
- baseline: g2b1 without block-max, TOP_10 p50 236 us on the 100k wiki slice

**Negative control**: with constant upper bound (no real per-block-max), the algorithm must score the same candidate set as without block-max; top-k must be identical.

**Kill criterion**: if TOP_10 p50 does not drop below 120 us (2x), block-max is not the dominant cost; re-profile before continuing.

**Dependencies**: none (can run in parallel with Stage B).

**Do not touch**: the LXS3 byte layout (this is an ADDITIVE column); the existing intersect kernel.

### Stage D: Fieldnorm + positions (H4, H5)

**What**: add 1-byte fieldnorm column; add positions column; re-run nDCG@10.

**Gate**:
- quality: nDCG@10 ≥ 0.58 with fieldnorm (from 0.479); nDCG@10 ≥ 0.85 with positions
- speed: index size increase ≤ 0.5% (fieldnorm); ≤ 100% (positions)
- baseline: g2b1 without fieldnorm/positions, nDCG@10 0.479, 424 B/doc

**Negative control**: fieldnorm constant (all docs = 200) must yield nDCG@10 ≈ 0.479; if not, the fieldnorm code path is broken.

**Kill criterion**: if fieldnorm does not lift nDCG@10 by ≥ 0.05, the quality gap is elsewhere (analyser, tokeniser); pivot to analyser work.

**Dependencies**: Stage C (block-max) should land first to isolate the quality effect.

**Do not touch**: the BM25 formula constants (k1=1.2, b=0.75) unless the owner approves a tuning sweep.

### Stage E: Whole-engine refinement (H6)

**What**: write T_refines_simple_index in apeiron-proof/corpus; configure Aeneas to extract the LXS3 reader + intersect/union kernels.

**Gate**:
- quality: `lake build proof/corpus` green; named theorem `refines_simple_index`; axiom cone closed (no sorry, no admit)
- speed: n/a (proof task)
- baseline: SafeTableRefinement Aeneas extraction (CAPACITY-4)

**Negative control**: flip one byte in the extraction; proof goes red; restoring returns to green.

**Kill criterion**: if the Aeneas configuration cannot extract the real Rust engine (only a toy model), this is a paper theorem not an engineering artifact; do not claim it.

**Dependencies**: Stages A-D (the engine must be stable before refining it).

**Do not touch**: the Rust engine source (the proof is a client, not a rewrite).

### Stage F: BLAKE3 dedup at 10B+ scale (H7)

**What**: cell codec + BLAKE3 dedup index on a synthetic 10-shard 1B-doc fleet.

**Gate**:
- quality: dedup index produces correct block offsets (no false positives)
- speed: index bytes ≤ 0.7x no-dedup baseline
- baseline: same fleet without dedup

**Negative control**: unique BLAKE3 per segment (constant perturbation) → dedup index is 0 entries; size is no-dedup size.

**Kill criterion**: if dedup ratio < 10% on the synthetic fleet, the workload does not have enough TOC replication to justify the dedup index.

**Dependencies**: Stage A (cell codec must exist).

**Do not touch**: the S3 protocol; the manifest schema.

### Decision points (owner chooses)

1. After Stage A: keep cell codec as performance story, or proofs-only?
2. After Stage C: is 70 us p50 good enough to proceed to quality work, or do we need more latency?
3. After Stage D: is nDCG@10 ≥ 0.85 the quality bar, or do we need phrase queries too?
4. After Stage E: is the refinement theorem worth the ongoing proof-maintenance cost?
5. After Stage F: does the 10B+ dedup win justify building the dedup index now, or defer to when we have a real 10B-doc workload?

## Cross-refs

- Part 1 (Definition): CgSKAMX4VYPD7i3IIb4mTX
- Part 2 (Where win/lose): 49Wjoq9TIQi25ASBH3zW2
- Part 3 (Hypotheses): ERo8UFswQlPCZ4nj9RlzQh
- Part 4 (Proofs): CEtsX5AldtxrBOqpM31IxO
- Part 6 (Risks + Owner Decisions): <to be created>

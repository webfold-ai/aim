# tantivy-analysis: where hashtrinity / apeiron / sangdb / .seed / blake3 beat tantivy + quickwit, with feature parity and no regression

Operately task `tantivy-analysis-where-BVl2NVa9BhcMxXhiTbnKFL` (Orca `task_011aba146af6`), project
`rivet-private-fork-sangdb-Egz6ydz335sy3OpheCty1a`. Branch `yokoszn/tantivy-analysis`.

Evidence grades used throughout: **V** read in primary source at the commit named, **INF** inferred
from documentation or a README, **UNV** asserted by a project and not verified here. SangStore is a
`BTreeMap` plus a log; it is **not** sangdb and nothing here is a sangdb result.

## 0. The one-paragraph answer

Tantivy's and quickwit's search engine is not beatable by a hash table, and the reason is not
speed, it is **order**: the FST/sstable term dictionary, the ascending posting lists, the bitpacked
128-doc blocks, the per-block max scores that drive Block-WAND, the columnar fast-field ranges and
the split-level time/partition pruning are all order-dependent, and a `hashtrinity::Table` has no
order by construction (V, `ref/tantivy/src/termdict/mod.rs:1-33`, `src/postings/`,
`ref/tantivy/src/fastfield/readers.rs:5-30`). What *is* beatable is everything around the engine: immutable
content-addressed segments keyed by blake3, a metastore that is a hash instead of a relational
table, incremental segment production with no merge, and a vector face that neither project has at
all (V: `grep -rn "hnsw\|faiss\|qdrant"` over `ref/quickwit` and `ref/tantivy/Cargo.toml` returns
nothing at these commits). The recommended architecture is therefore **not "hash instead of FST"**,
it is **content-addressed segments that keep an FST-class ordered term directory inside, plus a hash
face for everything that is point-looked-up**.

---

## 1. Sources read

| Source | Commit | Where | Grade |
|---|---|---|---|
| quickwit-oss/tantivy | `45bbb16` | `ref/tantivy` (depth 1, read-only) | V |
| quickwit-oss/quickwit | `8f865ff` | `ref/quickwit` (depth 1, read-only) | V |
| hashtrinity (README, proof map) | local `/home/ctown/projects/hashtrinity` | read-only | V for the README and `proof/THEOREMS.md` text, INF for the benchmark numbers it quotes |
| hashtrinity `Table` API | `src/lib.rs`, `src/algebra.rs` | local | V |
| hashtrinity fold forgery finding | `results-hashindex/FOLD_FORGERY.md` | local, from a prior task | V (a prior worker's finding, reproduced against the real crate on the box at the time) |
| apeiron | local `/home/ctown/projects/tim/apeiron` | read-only | V (README claims quoted as INF where they are measurements) |
| sangdb faces | local `/home/ctown/projects/sangdb/src/{lib.rs,vector.rs,lsh.rs}` | read-only | V |
| seed-format | local `/home/ctown/projects/seed-format/src/lib.rs` | read-only | V |
| SangStore architecture + testing | `/home/ctown/projects/rivet-objlog-wt/docs-internal/engine/sangstore/` | read-only | V |

---

## 2. What tantivy and quickwit actually do, component by component

### 2.1 Term dictionary

Two implementations in the same tree, selected by the `quickwit` feature (V,
`ref/tantivy/src/termdict/mod.rs:20-68`): the upstream default is an **FST** mapping term to
`TermOrdinal`, quickwit's fork build uses an **sstable** term dictionary. The module doc states the
FST is a "sorted mapping that associate each term to its rank in the lexicographical order", and
that `u64` terms are stored big-endian and `f64`/`i64` terms are order-preserving remapped so
lexicographic order equals numeric order. Public surface (V, `ref/tantivy/src/termdict/mod.rs:112-182`): `term_ord`
(exact), `ord_to_term`, `get`, `range()`, `stream()`, `search(automaton)`, and
`file_slice_for_range(key_range)`.

Cost: O(len(term)) per lookup, one or two cache lines of FST plus a value block read. Asymptotics
are O(log n) in the worst case, O(1) in practice after the FST root node is cached.

**Order-dependent features that break under a hash**: `ord_to_term` (ordinal is defined by sorted
rank), `range()`, `stream()`, `search(automaton)` (this is the implementation behind prefix, fuzzy,
regex and wildcard queries — `ref/tantivy/src/query/regex_query.rs:78` and `ref/tantivy/src/query/fuzzy_query.rs:182` both build a
`specialized_weight` over an `Automaton`), and `file_slice_for_range` (used to fetch only the
posting bytes for a key range). All four are load-bearing: regex and fuzzy are literally the
automaton path over the term dictionary. **A hash cannot replace an FST without losing prefix, range,
regex, fuzzy, wildcard and phrase-prefix queries** (V). It is not slower that would rule it out; it
is *incomplete*.

### 2.2 Postings, skip lists, Block-WAND

Posting lists are delta-1 encoded and bitpacked in blocks of `BitPacker4x::BLOCK_LEN` with a
per-block bit width selected by `num_bits_strictly_sorted` (V, `src/postings/compression/mod.rs:3,41`,
`ref/tantivy/src/postings/block_segment_postings.rs:79-160`). Skips are written every block and carry the block's first doc
id, its doc delta, and `encode_block_wand_max_tf` = the block max term frequency (V,
`ref/tantivy/src/postings/skip.rs:31-45`). `block_max_score` folds that max tf into the BM25 upper bound for
the block (V, `ref/tantivy/src/postings/block_segment_postings.rs:147-160`).

Scoring is Block-WAND: `BooleanWeight::for_each_pruning` calls `block_wand(term_scorers, threshold,
callback)` for a summing union and `block_wand_intersection(...)` for an intersection, and only
falls back to an unpruned union when the combiner does not support block-max (V,
`ref/tantivy/src/query/boolean_query/boolean_weight.rs:670-706`; `ref/tantivy/src/query/boolean_query/block_wand_union.rs:1-40`). The collector path
that drives it is `Weight::for_each_pruning`, documented as "useful for the TopDocs collector"
(same file).

Cost: conjunctive top-k over a segment is sublinear in the posting length *because* of the block
maxima and because posting lists are ascending. Both premises are order. A hash-set intersect
(two posting lists into a hash table, then scan) is O(len(a)+len(b)) with a hash probe per element
and no early exit; for the common case where both lists are long and their intersection is small,
the sorted galloping/skipped intersect wins by a wide margin. **Hash-set intersect is not a win; it
is a regression, and it is the shape most "replace the index with a Table" proposals would land on.**

### 2.3 Fast fields / columnar

`FastFieldReaders` wraps a `columnar::ColumnarReader` opened over one file per segment, and range
reads go through `columnar.read_columns(...)` with a bitpacked or byte-stream column per field
(V, `ref/tantivy/src/fastfield/readers.rs:5-30`). Columnar gives dense, monotone-mapped integer
columns and per-column codecs, which is what makes range queries and aggregations fast. Order again:
the column *is* the sorted/identity mapping from doc id to value.

### 2.4 Doc store

The store writer compresses fixed blocks of `const BLOCK_SIZE: usize = 16_384` bytes with LZ4 by
default (`Compressor::default()`), zstd behind a feature (V, `ref/tantivy/src/store/mod.rs:7,78`,
`ref/tantivy/src/store/writer.rs:22-65`, `ref/tantivy/src/store/compression_lz4_block.rs`). Random access decompresses one block.
This is a *whole-block* random-access codec, not a content-addressed object store.

### 2.5 Merge policy

`LogMergePolicy` (V, `ref/tantivy/src/indexer/log_merge_policy.rs:8-19`): min 8 segments per merge, min layer
size 10,000 docs, `level_log_size` 0.75, max 10M docs before merge, and a delete-ratio trigger
(default 1.0, i.e. deletes ignored, with the source itself calling that "not a very sensible
default"). Merging is a full re-read and rewrite of the merged segments (`src/indexer/merger.rs`),
with a merge scheduler (`merge_operation.rs`) and parallel merge threads. **Merge is the single
largest recurring cost in a tantivy index and it exists only because segments are mutable-in-place
LSD/W-merge files.** An append-only, immutable, content-addressed segment set does not need it.

### 2.6 Segment and split format

A tantivy segment is a directory of files (`term_dict`, `postings`, `fast_fields`, `store`,
`positions`) plus a meta file. Quickwit serializes the whole segment directory into **one object**,
`<split_id>.split`, and reads it back through `BundleStorage` (V,
`ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs:38-60`). The tail of the split carries
a **hotcache plus bundle metadata**, and the footer start is found by reading the last 16 bytes: a
fixed trailer `QWFT` + `u64 footer_start` + `u32 version`, with a legacy fallback that walks back
through the hotcache-length fields; the tail window default is 1 MiB (V, `ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs:155-260`).
So cold-start is: one `file_num_bytes`, one small tail range read, then hotcache in RAM and the
segment body fetched by range on demand. That is a good design and it is the part quickwit is
genuinely better than a local tantivy at.

### 2.7 Metastore, ingest, cross-split search

`SplitMetadata` (V, `ref/quickwit/quickwit/quickwit-metastore/src/split_metadata.rs:63-102`) is immutable per split and
carries `split_id`, `index_uid`, `partition_id`, `num_docs`, `uncompressed_docs_size_in_bytes`,
`time_range`, `create_timestamp`, `source_id`, `node_id`; `Split` wraps it with a mutable
`split_state`, `update_timestamp` and `publish_timestamp`. Leaf search returns `PartialHit`s
(`ref/quickwit/quickwit/quickwit-search/src/root.rs:137`) which are merged at the root, so the cross-split
fusion is a top-k merge over partial hits, and pruning is by partition and time range from
metastore columns. Ingest produces splits; the janitor merges and deletes them.

### 2.8 Vector / semantic

**Neither project has one.** `grep -rn "hnsw|faiss|qdrant"` over `ref/quickwit` (all `Cargo.toml`
and all `.rs`) returns nothing, and tantivy's `[features]` list at `ref/tantivy/Cargo.toml:140-160` has no ANN
dependency (V). This is the largest genuine capability gap in the comparison, and it is not a
tie: quickwit is lexical-only at `8f865ff`.

---

## 3. Where a hashtrinity Table is genuinely O(1), and what it costs

`hashtrinity::Table<K,V>` is a flat power-of-two array with one mutator `insert_with(k, v, merge)`
and four merges (`src/lib.rs`, `/home/ctown/projects/hashtrinity/src/algebra.rs:463`; V). The theorems that back it are on disk in
`proof/THEOREMS.md`: `RadixDescent.chain_separates_within_radix` (distinct keys separate within
`⌈W/b⌉` digit steps, so HashDOS is algebraically absent), `RadixDescent.home_balanced` (home is
exactly `2^(W-b)`-to-one), `RadixDepth.fold_is_lossy`, and `GroupProbe.winnow_exact` for the SIMD
group probe. **Read in the source: the Table keeps the key and compares it on `get_exact`; it does
not expose order, range scan, prefix, or a sorted iterator.**

Genuinely O(1) and genuinely better than tantivy:

| Use | Why a hash wins | Grade |
|---|---|---|
| Segment/split **address** (`blake3 -> pointer`) | content addressing needs equality, not order | V |
| Metastore **point lookup** of a split record | hash beat; already measured on this machine: `point_get__keys=1000000` 1331/1261 ns read without the index, 637/526 ns with it (`results-hashindex/TABLE.md`) | V (prior measurement) |
| **Doc-id -> doc** mapping for an already-fetched posting block | O(1) vs a sorted columnar read | V (structure) |
| Term **dedup / vocabulary counting** at index time | `count_by` is a fold, one `op` per symbol (`Song.Table.run` + `merge_is_state_fold`, V in `proof/THEOREMS.md`) | V |
| Id-set union/intersection for **small** posting lists and RRF dedup | `rrf` already does exactly this with `Table<u64, usize>` (`/home/ctown/projects/sangdb/src/vector.rs:274-300`) | V |
| Facet / filter value -> bitmask for small cardinalities | point lookup, no order needed | INF |

Already matched, no gain available:

- **Large posting-list intersect.** Sorted/skip intersect with block-max pruning beats a hash-set
  intersect. Do not attempt.
- **Per-term exact lookup inside a large dictionary.** An FST lookup is already one or two cache
  lines; a `Table` lookup costs a probe *plus* a key comparison. The honest expectation is parity at
  best, and the FST wins on memory because it stores the sorted key set once, compactly, and
  shares prefixes.
- **Range, prefix, regex, fuzzy, wildcard, phrase-prefix.** Impossible with a hash (§2.1).

### 3.1 The load-bearing security fact: the byte fold is forgeable

`hashtrinity::Coord for [u8]` is an **unkeyed** fold. For a key longer than 24 bytes whose last
16 bytes the caller chooses, the coordinate can be steered to any target in O(1), and
`Table::insert_with` overwrites on a coordinate match **without comparing keys**
(`results-hashindex/FOLD_FORGERY.md`, V, reproduced against the real crate on the box by a prior
worker). Consequences for this task:

- **A term dictionary keyed by tenant-chosen bytes must not be `hashtrinity::Table`.** Terms are
  attacker-influenced text. Either use a keyed hash with exact comparison, exactly as SangStore's
  optional index does (`CoordMap<u64, Bucket>` with `RandomState` and the full key compared inside
  the bucket, `docs-internal/engine/sangstore/architecture.md`), or keep an ordered dictionary.
- Note the direction of the attack: it needs no birthday collision, it is O(1), and it is a
  *write* attack (overwrite another key's value). Any design that puts a fold-collided write on the
  ingest path inherits it.
- `FreqMap` (no key kept, `2^-64` false positives) is unusable for anything that must reject
  non-members exactly.

---

## 4. Content addressing with blake3: what it buys and what it costs

The mechanism already exists in sangdb: `ChunkStore::put_chunk` dedups by
`to_hex(&blake3(data))` and is a no-op when the bytes are present (`/home/ctown/projects/sangdb/src/lib.rs:3150-3157`,
V); a version's `content_hash` folds parents **and** every TOC index segment, so "the same rows
indexed two different ways are two different artifacts, and re-committing the SAME rows with the
SAME indexes resolves to the SAME version and stores nothing new" (`/home/ctown/projects/sangdb/src/lib.rs:3420-3435`, V).

Buys:

1. **Dedup.** Identical segments across re-ingest, across tenants with shared boilerplate, and
   across the data/index split cost nothing.
2. **Immutable object-store cache keys.** A `blake3` key is a valid, verifiable HTTP cache key.
   Quickwit's split cache keys on `split_id` (`ref/quickwit/quickwit/quickwit-search/src/leaf.rs:128-156`), which is a
   random id, so its cache is only as good as its eviction. A content key is verifiable.
3. **Verification.** A fetched segment is checked against its name before use; corruption and
   truncation become detected, not silently served.
4. **Merge-free incremental.** Because a segment is immutable and content-named, adding a segment
   is a `put` and the index is the union of segment names. The `LogMergePolicy` tier disappears.
   This is the real win, and it is architectural, not microseconds.

Costs, stated plainly:

1. **Deletes.** An immutable segment set needs a tombstone or a delete-bitmap segment; tantivy's
   delete queue is in-place per segment.
2. **Segment count growth.** Without merges, per-query cost grows with the number of live segments
   (a k-way merge at search time). Compaction is still needed eventually; content addressing makes
   compaction *safe and idempotent* (identical output has an identical name) rather than
   unnecessary.
3. **Hash cost at write.** blake3 is fast (GB/s) and negligible against bitpacking and LZ4, but it is
   not free and it must cover the whole segment, so it is a second pass over the bytes unless it is
   fused into the writer.
4. **Nothing here is a substitute for the FST.** A blake3-named segment still needs its ordered
   internal term directory to answer a regex query.

---

## 5. Could `.seed` be the on-disk / wire format?

`seed-format/src/lib.rs` today is a **model checkpoint** format: `[header][tensor_table][tokenizer]`,
magic `BEDROCK\0`, version 1, each tensor `[name_len][name][ndims][shape...][dtype][data_len][data]`
(V). Its in-memory form is a `sangdb::Store<String, Tensor>`, i.e. a `hashtrinity` table keyed by
tensor name, and `write` iterates that table, which has **no order**: the byte layout of a seed is
therefore **not deterministic** today (V, `Seed::write` iterates `self.tensors.iter()`).

That is disqualifying for the use we would want. To carry index segments, `.seed` would have to
guarantee, and does not today:

- **Canonical ordering** of the tensor/segment table (sorted by name, or by declared `order`), so
  the same logical index serializes to the same bytes and therefore to the same blake3 name. Today
  it does not, so content addressing over `.seed` would produce a new name per run.
- **A stable framing discipline** for variable-length regions: the current layout is a bare
  concatenation with no directory and no checksums, so a reader cannot validate a stream it did not
  write.
- **A hash in the header**, or at least the content hash as the object's name, plus an integrity
  check per region.
- **Zero-copy or mmap-friendly reads.** `Data` fields are `Vec<u8>` owned inside the struct, and
  `read` reconstructs every tensor in RAM. An mmap'd segment reader that borrows byte ranges is the
  entire reason tantivy and quickwit are fast on cold start; `.seed` has no such shape.

sangdb already has the shape that works, and it is not `.seed`: `LexSegment<'a>` borrows
`&'a [u8]` out of a buffer, decodes three length columns once at `open`, and derives both offset
columns as prefix sums, so a lookup is a binary search plus one `O(1)` coordinate read, with
`prefix_range` returning the contiguous block that sorting buys (V, `/home/ctown/projects/sangdb/src/lib.rs:582-780`).
**Recommendation: keep `.seed` for model checkpoints; do not make it the segment format. Generalize
`LexSegment`'s discipline instead: header with magic/version/zones/region lengths, a bitpacked
directory of length columns, raw text heap, per-term coded posting blocks, and a blake3 name over
the whole thing.**

---

## 6. Where apeiron helps, and where it does not

Apeiron is `R[x]/(x^2 - sigma)` with a `Cell<R>` word kernel and a table that consumes it; the sign
of sigma is the only dial and it decides whether zero divisors exist and whether `discards` is
available (`/home/ctown/projects/tim/apeiron/README.md`, V for the text). Its own README is
scrupulous about the boundary: over `Z/2^64` only the *structural* half survives (commutativity,
associativity, unit, norm multiplicativity, order-free folding) and "the classification does not
transfer"; `Cell::<i64>::idem_plus()` does not even compile (V).

Where that helps *here*:

- The order-free fold (`merge_is_state_free`-style laws) is exactly what `fold_group` needs for
  incremental aggregation: a shard adds to a running table and a late shard merges with no re-scan
  (`/home/ctown/projects/sangdb/src/lib.rs:179-210`, V). That is the column/aggregation face, and it is a genuine match.
- The deterministic, keyed-coordinate table is the right shape for point lookups over ids and
  content hashes (dense coordinates, worst-case probe 1 for `CoordMap`).

Where it does not help:

- It cannot supply order. Any claim that apeiron/hashtrinity can replace the FST, the ascending
  posting list or the block-max skip is false regardless of the algebra.
- The `i64` boundary means no idempotent-halving face; anything needing `Discards` is not on the
  fast lattice.
- Apeiron's own published 16-thread comparison is explicitly withheld as unresolvable on a noisy
  machine (INF, its own README). Do not quote its single-thread 21-26% lead as an end-to-end claim.

---

## 7. Feature-parity matrix

`have` = exists in our code today (V from sangdb source), `partial`, `missing`, `impossible` =
cannot be done with a hash-ordered structure.

| Feature | tantivy / quickwit | Ours | Note |
|---|---|---|---|
| Exact term query | FST / sstable | **have** (`LexSegment::find`, `search`) | binary search today; parity on quality, slower on latency at 10^6+ terms (unmeasured) |
| Prefix query | automaton over FST | **have** (`LexSegment::prefix_range`, `PostingIndex::search_prefix`) | relies on sorted terms, not on a hash |
| Range / numeric term query | automaton/range | **have** (`LexSegment::find` + prefix sums) | |
| Regex / fuzzy / wildcard | `Automaton` (V) | **missing** | needs an ordered dictionary; a hash cannot answer it |
| Phrase / positions | position stream in postings | **missing** | needs positions, not just doc ids |
| BM25 scoring | fieldnorm + block-max | **missing** (posting membership only) | large piece of work; see §8 |
| Skip list + Block-WAND | yes (V) | **missing** | the main performance gap |
| Fast fields / columnar | columnar | **partial** (bit-packed length columns exist in the Lex directory) | |
| Facets | facet_reader | **missing** | |
| Aggregations | columnar readers | **partial** (`fold_group` covers group-by count/sum incrementally) | |
| Doc store (stored fields) | LZ4/zstd 16 KiB blocks | **missing** | |
| Stored-document retrieval | `fetch_docs` | **missing** | |
| Segment merge | LogMergePolicy | **not needed** if segments are immutable+content-addressed | a feature, not a gap |
| Split on object storage | bundle + hotcache + QWFT trailer (V) | **partial** (objlog segments + manifests + epoch fence, V) | different shape: a log mirror, not a split mirror |
| Metastore point lookup | SQL table | **have** (BTreeMap + optional hash index; measured 2.0-2.5x on 1M keys, V) | |
| Deletes | delete queue + merge | **missing** | |
| Snippets / highlighting | snippet module | **missing** | |
| MoreLikeThis | more_like_this | **missing** | |
| Vector / ANN | **absent in both** | **have** (`lsh::LshIndex`, `KdTree`, `rrf`) | our clearest win |
| Hybrid dense+sparse fusion | **absent** | **have** (`rrf`, V, `/home/ctown/projects/sangdb/src/vector.rs:274-300`) | |

---

## 8. No-regression test plan

1. **Borrow tantivy's own suites as the reference implementation.** Run the cases in
   `ref/tantivy/src/query/{regex_query.rs, fuzzy_query.rs, range_query/range_query.rs,
   phrase_query/phrase_query.rs}`, the term-dictionary property tests (`src/termdict/tests.rs`) and
   `src/indexer/merger_sorted_index_test.rs` against our structures, translating each case to
   our API. Any query class that cannot be expressed must be recorded as a gap, not skipped.
2. **Corpora.** (a) a Wikipedia slice (>= 10^6 docs, >= 10^7 distinct terms) for the page index;
   (b) MS MARCO passage or a BEIR subset (>= 10^5 passages) for the semantic index; (c) a
   synthetic Zipf corpus for controlled posting-length distributions, labelled SYNTHETIC.
3. **Metrics, all at fixed recall.** recall@k and nDCG@10 at fixed recall (so BM25-equivalent
   ranking is enforced before any latency claim), index size on disk, build throughput (docs/s and
   bytes/s), query p50/p99 **warm and cold** (cold = process restart, segment bytes fetched by
   range), and cold-start-to-first-hit.
4. **Fixed-cost baselines on the same machine, same run, release profile.** tantivy and quickwit
   built from `ref/` unmodified; the previous revision of our own code for A/B on every change.
5. **Negative controls.** Every "no regression" claim needs a run where the new code path is
   disabled (or deliberately broken) and the metric moves; a control that never moves proves
   nothing.
6. **Regression that already exists in our design and must be tested for:** the fold-forgery write
   path. Add a test that inserts a forged coordinate key and asserts the victim key is unchanged.

---

## 9. What was verified, and what was not

There is no compiled artifact in this task, so the verification gate is a **citation checker**
(`tools/check_citations.py`), because the deliverable is a document whose whole value is that its
citations resolve.

| Gate | Baseline | Result |
|---|---|---|
| `python3 tools/check_citations.py` | commit `76a8d96f`: no checker, 0 citations machine-checked | commit after this section: **27 structural citations and 25 content claims, 0 failures**, exit 0 |
| `python3 tools/check_citations.py --self-test` (negative control) | none | exit 0: the checker rejects a citation to a line past the end of the file and a citation to a file that does not exist |
| `cargo test` / `cargo clippy` counts | 0 tests, 0 clippy runs on the previous commit | **0 tests, 0 clippy runs**, unchanged, because no Rust was compiled (the build lane refused to start, §10) |

The checker failed first and found real defects: **10 content claims pointed at the wrong line** and
**16 citations named a path that does not resolve** (a bare `src/postings/skip.rs` that only made
sense relative to `ref/tantivy/`). All were corrected against the sources. A checker that had
passed on the first run would have proved nothing; this one did not.

No negative control is possible for the *analysis* itself, because the analysis changes no
behaviour. The one behavioural claim it inherits (fold forgery) carries its own reproduction from
the prior task (`results-hashindex/fold_forgery_check.rs`, run against the real crate on the box).

## 10. Microbenchmark: registered, then blocked

**Registered before measuring (2026-10-05 14:10 UTC, 2026-10-06 01:10 AEDT), in
`bench/termlookup/`:**

> **P1.** On the same term set, an exact-key-compare `hashtrinity::Table` point lookup will be
> **within 1.5x** of a tantivy FST `TermDictionary::get`, at 100k and 1M terms, median of 15
> repetitions of 200k Zipf-skewed 100%-hit queries.
> **Refutation rule.** P1 is refuted if the Table arm is more than 2x slower *or* more than 2x
> faster at either size, or if the two arms disagree on any query (the bench asserts equality of
> every arm's answer for every query and prints `mismatches`).
> **What would make the comparison honest rather than a win.** Even a Table win would be a win in
> *RAM-resident* lookup only; the FST is mmap-backed and its resident cost is bounded by the page
> cache, so the memory-footprint half of the claim is the one that matters and the bench records
> FST file bytes against the Table's RSS delta.

**Status: not measured. The measurement could not be run on this machine.**

Evidence (recorded, not narrated):

- Laptop build lane `cargo-slot` refuses to start: it gates on `MemAvailable >= 4500 MB` and
  `swap used <= 13500 MB` and `free disk >= 8000 MB`. Observed: `MemAvailable` 4140-4299 MB and
  swap 15.4 GB used. Probe log: `bench/cargo-slot-probe.log` (exit from the gate's wait loop, not
  from a compile).
- The test box `root@10.0.63.45` has **0 bytes free** on `/root` (`564G used, 100%`), so
  `box-cargo.sh` cannot build there either.
- Building `tantivy` from `ref/` unmodified is required for a baseline "built from source
  unmodified"; nothing was substituted.

So **no speed claim in this document is measured by me.** Every number quoted above is either read
from source (V), quoted from a prior task's committed measurement with its file named, or marked
INF. `bench/termlookup/src/main.rs` is committed **unbuilt**; it is a registered prediction with
its harness, not a result. It must be run before any latency claim about the term dictionary is
made in either direction.

---

## 11. Verdict

### Where the gain is real

| Rank | Claim | Evidence tier |
|---|---|---|
| 1 | **Content-addressed, immutable, blake3-named segments eliminate the merge tier and make incremental indexing merge-free.** | V (structure, both projects' source) + V (the dedup/version-hash mechanism already in sangdb) |
| 2 | **Vector / ANN / hybrid RRF is a capability neither project has at these commits.** | V (grep over both trees) |
| 3 | **Metastore point lookups are 2.0-2.5x faster with a hash index at 1M keys, measured on this machine** by a prior task, with a keyed hash and exact compare. | V (prior, named file) |
| 4 | **Dedup and verifiable object-store cache keys for free**, since the key is the content. | V |
| 5 | **Incremental group-by aggregation with no re-scan** (`fold_group`, order-free fold). | V (structure) |

### Where it is impossible or already matched

- Replacing the FST/sstable term dictionary, ascending postings, skip lists or Block-WAND with a
  hash: **impossible** (order) and, for large posting lists, a regression (sorted skipped intersect
  plus block-max pruning beats a hash-set intersect).
- Point-lookup latency at 1M terms: expected parity at best; unmeasured. Treat any "O(1) beats
  O(log n)" claim here as unproven hype until `bench/termlookup` runs.
- Storing index segments in `.seed` today: **not viable**, the table iteration order makes the bytes
  non-deterministic, so the blake3 name is not stable.

### What is hype, plainly

- "O(1) beats O(log n)" for a term dictionary. The log factor is 20 comparisons of cached memory
  against one hash probe plus a key compare, in a workload where the postings scan dominates by
  orders of magnitude.
- "HashDOS-immune by construction therefore safe." The fold is unkeyed and forgeable in O(1) for
  keys a caller shapes; the safety theorem is about collisions, not about adversarial keys.
- "Semantic/vector search parity with quickwit." Quickwit has none at `8f865ff`.
- Any 16-thread hashtrinity/apeiron speedup. Apeiron's own README declines to publish it.

### Recommended architecture

**Page index (BM25-ish lexical over pages).** Segments are immutable and content-addressed by
blake3. Inside a segment, keep a **sorted, order-preserving term directory** (the `LexSegment`
discipline: bit-packed length columns, raw text heap, per-term coded posting blocks, offsets as
prefix sums), i.e. keep the FST's *role*, do not replace it with a hash. Postings ascend by doc id
and are bitpacked per term. Add fieldnorm and positions, or accept the missing phrase/BM25 parity
explicitly. Add a skip structure with per-block max term frequency before optimizing anything else:
that, not the term lookup, is where query time is. Merge only when segment count hurts, and let
content addressing make the merge idempotent. Use the hash table only where the query is a point
lookup: segment address, doc-id map, facet bitmasks, term counts at index time.

**Semantic index.** Same segment container, same content addressing, same split/metadata machinery.
The lexical directory is optional here (embedding lookup is by id, not by term), so this is where
the hash table is genuinely at home. Ranking fusion across dense and sparse is already `rrf`.

**Vector DB.** `lsh::LshIndex` with candidate-gather plus exact rerank, falling back to a full scan
when buckets are empty (never less correct than brute force), plus `rrf` for hybrid fusion. The
missing pieces versus a production vector DB are deletion, persistence of the LSH tables, filters,
and multi-tenancy; content-addressed segment naming plus a tombstone segment covers deletion and
dedup for free.

**The metastore.** Keep SangStore's `BTreeMap<Vec<u8>, Chain>` plus WAL and objlog mirror for the
ordered, transactional part (split states, timestamps, leases), and use the optional hash index
exactly as built: `RandomState`-keyed coordinate with the **full key compared inside the bucket**.
Never `hashtrinity::Table` on tenant-influenced byte keys, and never `FreqMap` where non-members
must be rejected exactly.

## 12. What I did not do

- I did not measure anything. Section 9 explains why, with the gate output, and the prediction is
  registered so it can be run later without re-litigating the design.
- I did not build the corpora, run tantivy's test suites, or produce the recall/nDCG numbers the test
  plan calls for; no corpus was downloaded.
- I did not implement a hash term dictionary, a skip list, fieldnorm/positions or BM25, so the
  parity gaps in §7 are gaps in our code, verified only by reading `sangdb/src/lib.rs`.
- I did not verify hashtrinity's or apeiron's published benchmark numbers; they are quoted as INF
  from their own READMEs, and the one prior measurement I rely on
  (`results-hashindex/TABLE.md`) was produced by another task on this machine.
- `ref/` clones are depth 1, so I read the current `main` of each project, not the versions
  Quickwit ships in a release.
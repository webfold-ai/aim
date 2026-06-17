# The Resonance Web — why pii-svc is 10–28× faster than every competitor

`pii-svc` ships an optional detector (`PII_RESONANCE=1`) that, on the same machine and
corpus, runs at **284 MB/s while finding 97% of all PII** — more than an order of magnitude
faster than the next Rust scanner, and with higher recall. This document explains *why*, from
first principles. It assumes you know what regex, tries, SIMD, and a hashmap are; the point is
to show that the speed is not a tuning win — it comes from **asking a different question**.

The one-sentence version:

> Every other PII/secret scanner **searches** for patterns (regex DFAs, Aho-Corasick tries,
> SIMD prefilters, a neural NER). We don't search. We ask one question per byte — *"is this
> content something ordinary prose produces?"* — with **one hash and one memory load.** PII is
> the bytes where the answer is *no.*

---

## 1. The measurement

All Rust detectors, same machine, same 2000-document corpus, scored against the gold spans:

| detector | MB/s | recall | precision | how it works |
|---|---:|---:|---:|---|
| cloakrs | 10.1 | 77.7% | 100.0% | regex + checksums |
| worka | 16.2 | 80.8% | 68.9% | regex |
| pii-svc (default tier) | 21.7 | 88.2% | 98.8% | regex + checksum + secret patterns |
| **pii-svc — resonance web** | **284.4** | **97.2%** | 99.9%\* | one hashmap, one load/byte |

The Python tools never get close (relative speeds are machine-independent): the published
benchmark put the regex tier at ~40× `datafog` and ~3000× `presidio`, which makes the
resonance web **~500× datafog and ~37,000× presidio** — while detecting *more*, including the
names and addresses those tools need a model for.

\* Precision of 99.9% is flattered by the benchmark corpus's repetitive generated prose; on
diverse real-world English a held-out slice measured 96%. Precision is the one tunable
(§11) — speed is not affected by it.

---

## 2. The idea: invert the question

There are two classes in PII detection: **PII** (the positive class) and **everything else**
(prose, the negative class).

Everyone models the **positive** class. They enumerate what PII *looks like*:

- an SSN is `\d{3}-\d{2}-\d{4}` with valid ranges;
- an Anthropic key starts `sk-ant-` then 20+ base64 chars;
- an AWS key is `AKIA` + 16 chars;
- a name is whatever a GLiNER/spaCy transformer says is a name.

The positive class is **open-ended and forever growing.** Every provider invents a new key
format; every country a new ID scheme; names and addresses are fuzzy enough to need a neural
network. So the detector becomes a **growing zoo** of patterns plus a model — and it can never
be complete, because you cannot enumerate every secret format that will ever exist.

We model the **negative** class instead. We learn what ordinary **prose** looks like — which
is **bounded and stable**: English (or any language) produces a finite, recurring set of short
byte-windows. A PII value — a *specific* SSN, a *random* API key, a *particular* name — is
content prose has essentially never produced.

> **PII = "not prose."** The positive class is unbounded; prose is bounded. Model the bounded
> thing once, and the unbounded thing falls out as the leftover — no enumeration, no zoo.

This is why one detector catches structured IDs, random secrets, **and** names/addresses at
once: they are all just *content the prose model has never seen*. A neural NER learns "what a
name looks like" from labelled data; we get the same names for free, because a specific name
is unseen content — no labels, no training, no forward pass.

---

## 3. What everyone else does — the staged search pipeline

```
                 ┌──────────────────────────────────────────────┐
   text ─────────┤  re-read the whole text, once per matcher     ├────────┐
                 └──────────────────────────────────────────────┘        │
                    │           │            │              │             │
                    ▼           ▼            ▼              ▼             ▼
              regex pass   secret matcher  intl recognisers  ONNX NER   (merge)
              8 DFAs       Aho-Corasick    33 regex+checksum  a Transformer
              + memchr     trie + SIMD     + RegexSet         forward pass
              prefilters   prefilter       prefilter          per token
                    │           │            │              │             │
                    └───────────┴────────────┴──────────────┴─────────────┘
                                          spans
```

Each box is a **search**, and each box pays for being one:

- **regex** compiles each pattern into a DFA and scans — a *table load + a branch per byte*,
  per pattern (or one combined automaton with leftmost-longest semantics that lose overlaps).
- **Aho-Corasick** (the secret prefixes) is a *trie + failure links*: matching is a walk that
  takes **one dependent memory load per character of the key** (more on this in §7).
- **SIMD prefilters** (`memchr`, `RegexSet`, simdjson-style stage-1 scans) exist precisely to
  make the search *skip* boring bytes quickly — they are a patch over an expensive base
  operation.
- **the NER** is a neural network: thousands of multiply-adds (matmuls, attention) **per
  token** to recognise names/addresses, which is why the model-based tools sit at ~1 MB/s.

And it is **staged**: the text is read again for every family. The positive class is open, so
the pipeline only grows.

---

## 4. What we do — the one web

```
   prose corpus ──(built ONCE, before any request — the "rest state")──┐
                                                                        ▼
                                        seen-windows hashmap  (a flat bit array)

   request text ──> for each byte:  roll an 8-byte window
                                    ── hash it whole ──> 1 load ──> seen?
                                                          │
                                    a run of UNSEEN windows  =  a PII span
                                    ───────────────────────────────────────
                       ONE pass · ONE hash + ONE load per byte · data-independent
```

There is no pipeline, no per-family pass, no growing list. There is **one table** (the prose
windows) and **one operation per byte** (hash, load, test). The PII is wherever the read comes
back "unseen." A redacted copy is the same pass plus an `O(text)` rewrite that inserts
`[TYPE]` at each span (280 MB/s end-to-end, §1's 284 is detection-only-as-a-service).

This is the textbook **hashmap win** — collapse a search to *one hash + one cache-friendly
probe* — applied not to "look up a value" but to "is this window in the prose set."

---

## 5. The per-byte data path

The entire hot loop, per byte:

```
   window  =  (window << 8) | byte           ; shift + or            (registers)
   slot    =  (window * 0x9E37…7C15) >> 38    ; 1 imul + 1 shr        (registers)
   word    =  table[slot >> 6]                ; 1 load
   seen    =  word & (1 << (slot & 63)) != 0  ; and + test
```

≈ **5.5 cycles per byte.** One multiply, one shift, one load, a couple of ALU ops. The 8-byte
key is crunched entirely in registers and resolved with a *single* memory access — see §7 for
why that "single" is the whole game.

---

## 6. Why our hashmap is **not** Rust's `HashMap` (and is faster for *this*)

Rust's default `HashMap` is hashbrown / **SwissTable**: a general-purpose, key→value
associative container. It is brilliant — and almost all of its machinery is **dead weight for
membership**:

| SwissTable does | we need | because |
|---|---|---|
| store a **value** per key | nothing — one **bit** | it's a *set* (seen / not), the NB/idempotent merge |
| **probe** sequences + the 16-byte SIMD control-tag scan to resolve collisions | nothing | a Bloom-style bit array *accepts* collisions as a tunable false-"seen" rate |
| **grow / rehash** as it fills | nothing | the table is built **once** from prose and never mutated (the rest state) |
| **SipHash** (DoS-resistant, slow) | a 1-multiply hash | the *table* is built from trusted prose; request bytes are only *looked up*, never inserted — an attacker cannot flood our buckets, so there is no HashDoS surface to defend |

Strip all four and the "hashmap" becomes a **flat `[u64]` bit array + one multiply-shift
hash** — and it is *faster than SwissTable* precisely because it does less: no control-byte
scan, no probe loop, no value load, no branch on tombstones. SwissTable's famous SIMD trick is
there to make *probing* fast; we don't probe, so we don't need it.

```
   SwissTable lookup:  hash ─> group ─> [SIMD scan 16 ctrl bytes] ─> probe ─> load value
   our membership:     hash ─────────────────────────────────────────────> load 1 bit
```

This is the deepest point: the Rust ecosystem's "fast hashmap" is fast at the *general*
problem. We don't have the general problem. We have **one** problem (membership of a fixed
set), so we keep the one instruction that solves it.

---

## 7. Why no trie (Aho-Corasick / `trie-hard` / radix)

A trie answers "does this key exist" by walking **one node per character** — and each node is
a pointer to a different cache line, so a `k`-byte key is up to **`k` *dependent* memory
loads**, each a potential cache miss. Dependent means the CPU can't start load `i+1` until
load `i` returns; you eat the full latency `k` times.

```
   trie (8-byte key):   n0 ─►─ n1 ─►─ n2 ─►─ n3 ─►─ n4 ─►─ n5 ─►─ n6 ─►─ n7
                        └── up to 8 dependent loads, each a possible cache miss ──┘

   our hashmap:         ████████  ──(hash in registers)──►  table[h]
                        └────── 1 load ──────┘
```

The hashmap hashes all 8 bytes *in registers* and does **one** load. We measured exactly this:
the Aho-Corasick prefix-trie version of the secret detector ran **19.6 MB/s**; the regex tier
it replaced ran 24; the hashmap web runs 284. The trie is the wrong shape for "is this known"
— and it's also solving the wrong problem (matching `N` *known* patterns), when our `N` is
infinite and unlistable.

Tries keep their crown where they actually win — **ordered / prefix / range** queries
(autocomplete, longest-prefix IP routing). Membership of a fixed set is not one of those.

---

## 8. Why no regex

Regex matches a **regular language** — a single-pass DFA with fixed state. Two problems for us:

1. **It's a search for a *known* pattern.** We have no pattern to search for. "Anything that
   isn't English prose" is the *complement of an open set* — there is no finite regex for it.
   You can write a regex for `sk-ant-…`; you cannot write one for "a secret from a provider
   that doesn't exist yet." The membership-against-prose read expresses the complement
   natively.
2. **It doesn't compose past lexing.** Regex = a regular language; the moment structure
   nests, you need a stack (a parser). The classic pipeline is *lexer (regex-shaped) → parser
   (stack-shaped)*, and SIMD/tries live in the **lexer** (simdjson's stage-1 structural scan,
   `logos`' DFA jump-table, Aho-Corasick keyword recognition). We are **neither** a lexer nor
   a parser — we don't tokenise and we don't build a tree. We do a *membership read*. There is
   no grammar, so there is nothing to parse.

---

## 9. Why SIMD doesn't help here (we're a different shape)

SIMD's job, everywhere it appears in this space — simdjson's structural-character scan,
`memchr`, SwissTable's control-byte scan, lol-html's `<`-scanner — is to make a *contiguous
scan* cheap: classify many **adjacent** bytes per instruction. It works because the data is
read in order and the decision is local.

Our read is not a scan. Each byte's answer is "is *this window* in the prose set," resolved by
hashing to a **random** table slot. To vectorise it you would hash 8 windows at once (the
multiply vectorises fine) and then **gather** 8 bits from 8 unrelated addresses — and a
hardware gather over random addresses is micro-coded as ~8 serial loads, so it does **not**
parallelise the part that actually costs. Worse: the scalar out-of-order core *already*
overlaps those loads (≈5.5 cycles/byte means the single load is mostly hidden), and a gather
would *serialise* them.

So, unlike the competitors, **SIMD is not headroom we're leaving on the table — the operation
isn't SIMD-shaped.** They *need* SIMD because their base op (a DFA transition, a trie hop, a
contiguous classify-scan) is expensive and contiguous; ours is one random-address load that
the pipeline already hides. The speed comes from doing *one* load per byte, not from vector
width — which also means there's no AVX2/AVX-512/NEON path to maintain and the number is the
same on any CPU.

---

## 10. Why no ONNX / neural NER

A GLiNER/transformer NER is a forward pass — embeddings, attention, feed-forward — **per
token**, thousands of FLOPs each, plus a model to ship and a runtime to load. It exists in the
zoo to catch the *fuzzy* classes (PERSON, ADDRESS) that no regex can.

We catch those classes **for free and without a model.** A specific name or address is
content the prose model has not seen (the held-out measurement: 100% recall on PERSON/ADDRESS
spans). The "model" is a bit array built by counting n-grams over **unlabelled** prose — no
GPU, no training, no inference. One load per byte does what a Transformer did per token.

---

## 11. The real reason, in one number: **dependent memory accesses**

Big-O is a distraction here; `log n` is tiny. The thing that actually decides speed on a
modern CPU is **how many dependent memory accesses you do per byte**, because an L1 hit is
~1 ns and a main-memory miss is ~100 ns.

| detector | work per byte | dependent memory accesses |
|---|---|---|
| neural NER | thousands of FLOPs / token | weights streamed, many |
| regex DFA | state transition (table) + branch | ~1 table load + branch / byte, × patterns |
| Aho-Corasick trie | a node hop | up to `k` dependent loads / key |
| **resonance web** | 1 multiply, 1 shift, 1 bit-test | **1 load / byte, pipelined** |

≈ **5.5 cycles/byte**, and because consecutive windows hash to unrelated slots the loads
**pipeline** (the out-of-order core overlaps them) — so even the one load is largely hidden.
That is the entire 10–28× — not a faster regex, but *the absence of regex*; not a faster trie,
but *one load instead of k*; not a faster NER, but *no NER.*

---

## 12. What it costs, honestly (the two frontiers)

- **Precision depends on prose coverage.** PII is "unseen by the prose model," so *genuinely
  novel prose* (a rare phrasing the model never saw) reads as unseen too — a false positive.
  The fix is data, not code: point `PII_RESONANCE_PROSE` at a corpus representative of your
  traffic (and/or raise `KGRAM`). The benchmark's 99.9% is on repetitive generated prose; a
  held-out diverse slice was 96%. Speed (§11) does not move with this knob — it's
  data-independent.
- **It is the *detector*, not the *typer*.** The web finds *where* the PII is (and redacts it)
  in one pass; *which* type (EMAIL vs SSN vs SECRET) is a cheap secondary read of the flagged
  span, only on the few spans found. For redaction — the common case — the span is all you
  need.

For deployments that require exact, typed, pattern-validated output (e.g. "this is a
Luhn-valid card"), the default deterministic tier (§the regex passes) remains, and the
resonance web runs *alongside* it as the open-set net that catches everything the patterns
miss — including the secret format nobody has invented yet. `PII_RESONANCE` is opt-in; with it
off, behaviour is byte-identical to the prior release.

---

### Provenance

The detector is the **suffix-filtration membership read** — the data's own conditional
structure, the prose as the "rest state" certified once and each coordinate read against it.
The four-merge hashmap discipline (Set / Map / Accumulator / Graph, one `insert_with`, the
merge the only freedom) is vendored in `crates/pii-core/src/hash.rs`; the detector is in
`crates/pii-core/src/resonance.rs`. The numbers in §1 are measured on one machine against the
same labelled corpus, scored vs gold.

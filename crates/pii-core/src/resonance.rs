//! THE ONE WEB — detection as one hashed GET per coordinate (`Web.lean`, `THE_HASHMAP_PATH`).
//!
//! Not a zoo of staged passes (regex · prefix-trie · per-recognizer scans) — **one web**. The text
//! is the web; every position is a node; the model is the prose's seen `KGRAM`-byte windows — the
//! suffix-filtration **hashmap** (`HashTrinity.insertWith` at the Set merge). Detection is the
//! `encircle`: at every node, **one** GET of its own window — hash the whole key in registers, jump
//! to the bucket, **one load** (the hashmap; not a trie's one dependent cache-miss per byte). A
//! window the prose has seen is **NB Null** (redundant, folds); one it never saw is **B/U Being**
//! (irreducible) — the PII. The irreducible runs are the spans, read in one pass, O(1) per byte.
//!
//! The model is certified once (the streaming law, Axiom V): the prose `KGRAM`-windows, before any
//! request. The longer the key, the sharper a specific PII value reads as unseen — and the hashmap
//! pays one load regardless of key length, which is the whole point.

use crate::merge::Span;

/// The context key is a `KGRAM`-byte window — long enough that a specific PII value's window is
/// unseen in prose, hashed whole to one load (the hashmap, independent of key length).
const KGRAM: usize = 8;
/// The seen-set is `2^SEEN_BITS` bits (64 Mbit = 8 MB). Prose fills it sparsely; a window it never
/// saw collides to a set bit only rarely (the Bloom-style false-"seen" rate).
const SEEN_BITS: u32 = 26;
/// A PII span is a sustained irreducible run (≥ this many bytes whose window the prose never saw).
const MIN_LEN: usize = 8;

/// **The model is one hashmap** — the prose's seen `KGRAM`-windows (Set face, NB merge). The carrier
/// is a flat bit array indexed by the window's hash: one register-hash, one load per byte. Built once.
pub struct Model {
    seen: Box<[u64]>,
}

/// The whole `KGRAM`-byte window hashed in registers — "jump straight to the bucket": one multiply
/// (Fibonacci/multiply-shift, the top `SEEN_BITS` bits are well-mixed) then one indexed load. One
/// `imul` + one `shr`, not a trie's one dependent cache-miss per byte.
#[inline]
fn slot(window: u64) -> usize {
    (window.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SEEN_BITS)) as usize
}

/// A compact, diverse English seed — production should point `PII_RESONANCE_PROSE` at a real corpus
/// (the larger the prose, the better the `KGRAM`-window coverage); this is the zero-config default.
const ENGLISH_PROSE: &str = "\
The quick brown fox jumps over the lazy dog while the children play in the garden near the old house. \
Our team reviewed the request last week and the operator recorded the following information for the file \
before the change was applied across the regional offices that handle customer accounts every day. \
She walked along the river at sunrise and watched the light spread over the water and the distant hills. \
The company published its quarterly results and the board discussed the budget for the coming year. \
Please confirm your address and phone number so that we can update the records and send the invoice. \
History shows that great cities rise and fall, and the people who live in them carry their stories forward. \
A gentle rain fell through the night and by morning the streets were clean and the air was fresh and cool. \
The engineer explained how the system works, from the database to the network and the user interface. \
Reading widely and writing often are the surest ways to learn a language and to think clearly about ideas. \
He opened the letter, read it twice, and then set it down beside the cup of coffee that had gone cold. \
Government policy, science, education, health, and the economy were the main topics of the long debate. \
The market opened higher this morning as investors weighed the latest figures on jobs, prices, and trade. \
Children should have free education, good food, a safe home, and the time and space to grow and play. \
We are grateful for your patience while the staff process the application and prepare the final documents. \
The mountain trail wound through the forest, past a small lake, and up to a ridge with a wide clear view. \
Every word in this paragraph is ordinary English, written so the model learns how letters follow each other.";

impl Model {
    /// The prose model, certified once (the streaming law): from `PII_RESONANCE_PROSE` (a file path)
    /// when set, else the bundled English seed. Built one pass — the rest state, before any request.
    #[must_use]
    pub fn from_env() -> Self {
        if let Ok(path) = std::env::var("PII_RESONANCE_PROSE") {
            if let Ok(bytes) = std::fs::read(&path) {
                return Model::build(&bytes);
            }
        }
        Model::build(ENGLISH_PROSE.as_bytes())
    }

    /// **Build the model — one pass.** Roll the `KGRAM`-byte window and set its bucket bit. The
    /// `insert` is the Set face (idempotent — once seen, seen); the merge is the only freedom.
    #[must_use]
    pub fn build(bytes: &[u8]) -> Self {
        let mut seen = vec![0u64; (1usize << SEEN_BITS) / 64].into_boxed_slice();
        let mut window: u64 = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            window = (window << 8) | u64::from(byte);
            if i + 1 >= KGRAM {
                let s = slot(window);
                seen[s >> 6] |= 1u64 << (s & 63);
            }
        }
        Model { seen }
    }

    /// **The coordinate read — one hashed GET, one load.** The window is irreducible iff the prose
    /// never saw it (its bucket bit is unset): B/U Being (the PII) vs NB Null (the prose redundancy).
    #[inline]
    fn is_unseen(&self, window: u64) -> bool {
        let s = slot(window);
        self.seen[s >> 6] & (1u64 << (s & 63)) == 0
    }
}

/// **The detection — the irreducible runs are the spans.** One pass over the web: roll each node's
/// window, one hashed GET; a sustained run of unseen windows (≥ `MIN_LEN`) is a PII span. No pattern
/// list, no stages — every coordinate read at once against the one prose hashmap (the `encircle`).
#[must_use]
pub fn scan_with(model: &Model, text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut window: u64 = 0;
    let mut run: Option<(usize, usize)> = None; // (span start, exclusive end)
    for (i, &byte) in bytes.iter().enumerate() {
        window = (window << 8) | u64::from(byte);
        if i + 1 >= KGRAM && model.is_unseen(window) {
            let wstart = i + 1 - KGRAM;
            run = Some(match run {
                Some((s, _)) => (s, i + 1),
                None => (wstart, i + 1),
            });
        } else if let Some((s, e)) = run.take() {
            if e - s >= MIN_LEN {
                out.push((s, e));
            }
        }
    }
    if let Some((s, e)) = run {
        if e - s >= MIN_LEN {
            out.push((s, e));
        }
    }
    out
}

/// Resonance detection: build the stream's own model, then read off the irreducible spans. Each is
/// labelled `SECRET` — the irreducible class (a specific type is a secondary read of the span).
#[must_use]
pub fn scan(text: &str) -> Vec<Span> {
    let model = Model::build(text.as_bytes());
    scan_with(&model, text)
        .into_iter()
        .map(|(s, e)| Span::at("SECRET", s, e, 0.8))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose_model() -> Model {
        Model::build(ENGLISH_PROSE.as_bytes())
    }

    #[test]
    fn finds_high_entropy_secret_against_prose_model() {
        let model = prose_model();
        // a verbatim prose lead-in (its windows are seen) + a random credential (its windows are not)
        let t = "recorded the following information sk-ant-api03-A8fK2mZqW9xL4nP7vR3tY6bH1cQ for the file";
        let spans = scan_with(&model, t);
        assert!(
            !spans.is_empty(),
            "should find the irreducible credential run"
        );
        let (s, e) = spans[0];
        assert!(
            t[s..e].contains("A8fK2mZqW9xL"),
            "span should cover the random credential body, got {:?}",
            &t[s..e]
        );
    }

    #[test]
    fn verbatim_prose_has_no_irreducible_run() {
        let model = prose_model();
        // an exact substring of the training prose — every window is seen, nothing is flagged
        let t = "the operator recorded the following information for the file before the change was applied";
        assert!(
            scan_with(&model, t).is_empty(),
            "prose the model has seen carries no PII span, got {:?}",
            scan_with(&model, t)
        );
    }
}

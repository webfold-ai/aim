//! `tmatch` — write `regex` syntax, run on a zero-dependency engine. The in-tree replacement for
//! the `regex` crate: same `Regex::new` / `is_match` / `find` / `find_iter` shape, no `regex`,
//! `regex-automata`, `regex-syntax`, or `aho-corasick` pulled in (a meaningful WASM-bundle and
//! build-time saving for the local-first browser/worker builds).
//!
//! The engine is the membership/streaming primitive, not a backtracking NFA: every alternative
//! carries a prefilter, so the per-byte cost is one hashed window GET (literal-led alternatives) or
//! one class-table GET (class-led), and the linear segment program is *verified* only at candidate
//! positions — never per-position-per-alternative, and one non-literal alternative can't drag the
//! literals onto a slow path. No catastrophic backtracking by construction.
//!
//! Supported syntax (the subset pii-core's detectors use): literals, top-level alternation `a|b|c`,
//! char classes `[...]` / `[^...]`, `.`, the escapes `\d \w \s \D \W \S` and `\.\-\+…`, quantifiers
//! `* + ? {n} {n,} {n,m}`, and `\b` word boundaries. Non-capturing groups, captures, and
//! backreferences are intentionally out of scope — patterns that need them are expressed as
//! top-level alternation or a direct byte validator (the framework move: collapse the regex to the
//! check it stands for).

/// A match span (byte offsets, `end` exclusive) — the `regex::Match` shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
}
impl Match {
    #[must_use]
    pub fn start(&self) -> usize {
        self.start
    }
    #[must_use]
    pub fn end(&self) -> usize {
        self.end
    }
    #[must_use]
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start..self.end
    }
}

/// One segment of a linear pattern: an exact literal, a class repeated `[min,max]`, or `\b`.
#[derive(Clone)]
enum Seg {
    Lit(Vec<u8>),
    Class { mask: Box<[bool; 256]>, min: usize, max: usize },
    WordB,
}

const C: u64 = 0x9E37_79B9_7F4A_7C15;

/// The unified prefiltered engine. Literal-led alternatives use a membership prefilter (one window
/// GET/byte); class-led use a stateless class GET (`class_first[byte]`). Verify fires only on a hit.
#[allow(clippy::struct_excessive_bools)]
pub struct Regex {
    alts: Vec<Vec<Seg>>,
    k: usize,
    lit_bits: u32,
    lit_seen: Vec<u64>,
    lit_map: std::collections::HashMap<u64, Vec<usize>>,
    has_lit: bool,
    class_first: Box<[bool; 256]>,
    /// the B/Map dispatch (the carrier note): `class_dispatch[b]` = exactly the class alternatives
    /// whose first byte includes `b`. A digit routes only to the digit-led patterns, an uppercase
    /// letter only to the upper-led ones — so the per-byte cost is the few alternatives that could
    /// start here, never the whole class set. This is what makes the sweep O(1)-per-byte, not O(N).
    class_dispatch: Vec<Vec<usize>>,
    has_class: bool,
    /// per-alt: `Some(bytes)` if the alt is a single literal — verified by inline compare
    pure_lit: Vec<Option<Vec<u8>>>,
    /// the union prefilter: `true` for any byte that could START some alternative (literal first
    /// bytes ∪ `class_first`). The cheap O(1) prose skip — the streaming "certify the rest once":
    /// a byte not here can begin no match, so the tagged walk advances past it without a hash.
    first_byte: Box<[bool; 256]>,
    /// the literal-prefix first bytes only. Gates the membership hash: a byte that begins no literal
    /// prefix (e.g. a digit, when the only literals are `https://`/`http://`) skips the hash entirely
    /// — so a class-led pattern set pays no per-byte hash for the literals riding alongside it.
    lit_first: Box<[bool; 256]>,
    anchored_start: bool,
    anchored_end: bool,
    src: String,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// the window at `i` as a little-endian u64, masked to the key width by `kmask` (safe, bounds-checked).
#[inline]
fn window(hay: &[u8], i: usize, kmask: u64) -> u64 {
    let mut pre = [0u8; 8];
    let avail = (hay.len() - i).min(8);
    pre[..avail].copy_from_slice(&hay[i..i + avail]);
    u64::from_le_bytes(pre) & kmask
}

/// index of the first CONSUMING seg (skip leading zero-width `\b`), if any.
fn lead_idx(segs: &[Seg]) -> Option<usize> {
    segs.iter().position(|s| !matches!(s, Seg::WordB))
}

/// the set of bytes an alternative can START with — its dispatch key. Skips zero-width `\b`, ORs in
/// each leading class/literal, and keeps going PAST an optional seg (`min == 0`, e.g. `\(?`/`\+?`)
/// to the next, so `\(?[2-9]…` dispatches on `(` *and* `2`–`9`. A naive "first seg only" reading
/// drops the digits behind an optional paren — the bug that hid `415-555-1212` from the sweep.
fn first_byte_mask(segs: &[Seg]) -> [bool; 256] {
    let mut m = [false; 256];
    for seg in segs {
        match seg {
            Seg::WordB => {} // zero-width — the byte may begin at the next seg
            Seg::Lit(v) => {
                if let Some(&b) = v.first() {
                    m[b as usize] = true;
                }
                break; // a literal consumes ≥ 1 byte
            }
            Seg::Class { mask, min, .. } => {
                for b in 0..256 {
                    if mask[b] {
                        m[b] = true;
                    }
                }
                if *min >= 1 {
                    break; // consumes ≥ 1 byte → the first byte is settled
                }
                // min == 0 (optional) → the next seg can also supply the first byte
            }
        }
    }
    m
}

// ── parser ────────────────────────────────────────────────────────────────
struct P<'a> {
    s: &'a [u8],
    i: usize,
}
impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn bump(&mut self) -> Option<u8> {
        let c = self.peek();
        if c.is_some() {
            self.i += 1;
        }
        c
    }

    /// parse one class atom -> a 256 mask (also used for a single literal byte)
    #[allow(clippy::too_many_lines)]
    fn class_atom(&mut self) -> Result<[bool; 256], String> {
        let mut m = [false; 256];
        match self.bump().ok_or("unexpected end")? {
            b'.' => {
                m.fill(true);
                m[b'\n' as usize] = false;
            }
            b'\\' => {
                let e = self.bump().ok_or("dangling escape")?;
                match e {
                    b'd' => {
                        for x in b'0'..=b'9' {
                            m[x as usize] = true;
                        }
                    }
                    b'D' => {
                        m.fill(true);
                        for x in b'0'..=b'9' {
                            m[x as usize] = false;
                        }
                    }
                    b'w' => {
                        for x in 0..=255u8 {
                            if is_word(x) {
                                m[x as usize] = true;
                            }
                        }
                    }
                    b'W' => {
                        for x in 0..=255u8 {
                            if !is_word(x) {
                                m[x as usize] = true;
                            }
                        }
                    }
                    b's' => {
                        for &x in b" \t\n\r\x0c" {
                            m[x as usize] = true;
                        }
                    }
                    b'S' => {
                        m.fill(true);
                        for &x in b" \t\n\r\x0c" {
                            m[x as usize] = false;
                        }
                    }
                    other => m[other as usize] = true, // \. \- \+ \\ etc -> literal
                }
            }
            b'[' => {
                let neg = self.peek() == Some(b'^');
                if neg {
                    self.i += 1;
                }
                let mut set = [false; 256];
                while let Some(c) = self.peek() {
                    if c == b']' {
                        self.i += 1;
                        break;
                    }
                    if c == b'\\' {
                        // shorthand classes (\d \w \s …) expand into the set; other escapes are literal
                        match self.s.get(self.i + 1).copied() {
                            Some(b'd') => {
                                self.i += 2;
                                for x in b'0'..=b'9' {
                                    set[x as usize] = true;
                                }
                                continue;
                            }
                            Some(b'D') => {
                                self.i += 2;
                                for x in 0u16..256 {
                                    if !(48..=57).contains(&x) {
                                        set[x as usize] = true;
                                    }
                                }
                                continue;
                            }
                            Some(b'w') => {
                                self.i += 2;
                                for x in 0..=255u8 {
                                    if is_word(x) {
                                        set[x as usize] = true;
                                    }
                                }
                                continue;
                            }
                            Some(b'W') => {
                                self.i += 2;
                                for x in 0..=255u8 {
                                    if !is_word(x) {
                                        set[x as usize] = true;
                                    }
                                }
                                continue;
                            }
                            Some(b's') => {
                                self.i += 2;
                                for &x in b" \t\n\r\x0c" {
                                    set[x as usize] = true;
                                }
                                continue;
                            }
                            Some(b'S') => {
                                self.i += 2;
                                for x in 0u16..256 {
                                    if !b" \t\n\r\x0c".contains(&(x as u8)) {
                                        set[x as usize] = true;
                                    }
                                }
                                continue;
                            }
                            Some(_) => self.i += 1, // backslash before a literal; read the literal below
                            None => return Err("dangling escape in class".into()),
                        }
                    }
                    let Some(lo) = self.bump() else { continue; };
                    if self.peek() == Some(b'-') && self.s.get(self.i + 1) != Some(&b']') {
                        self.i += 1; // '-'
                        let hi = self.bump().ok_or("bad range")?;
                        for x in lo..=hi {
                            set[x as usize] = true;
                        }
                    } else {
                        set[lo as usize] = true;
                    }
                }
                if neg {
                    for x in 0..256 {
                        m[x] = !set[x];
                    }
                } else {
                    m = set;
                }
            }
            lit => m[lit as usize] = true,
        }
        Ok(m)
    }

    fn quant(&mut self) -> (usize, usize) {
        match self.peek() {
            Some(b'*') => {
                self.i += 1;
                (0, usize::MAX)
            }
            Some(b'+') => {
                self.i += 1;
                (1, usize::MAX)
            }
            Some(b'?') => {
                self.i += 1;
                (0, 1)
            }
            Some(b'{') => {
                self.i += 1;
                let mut n = String::new();
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() {
                        n.push(c as char);
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                let min: usize = n.parse().unwrap_or(0);
                let max = if self.peek() == Some(b',') {
                    self.i += 1;
                    let mut mx = String::new();
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            mx.push(c as char);
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    if mx.is_empty() {
                        usize::MAX
                    } else {
                        mx.parse().unwrap_or(min)
                    }
                } else {
                    min
                };
                if self.peek() == Some(b'}') {
                    self.i += 1;
                }
                (min, max)
            }
            _ => (1, 1),
        }
    }

    /// parse one alternative into a segment program; returns (segs, `anch_start`, `anch_end`)
    fn alt(&mut self) -> Result<(Vec<Seg>, bool, bool), String> {
        let mut segs = Vec::new();
        let mut anch_start = false;
        let mut anch_end = false;
        while let Some(c) = self.peek() {
            if c == b'|' {
                break;
            }
            if c == b'^' {
                self.i += 1;
                anch_start = true;
                continue;
            }
            if c == b'$' {
                self.i += 1;
                anch_end = true;
                continue;
            }
            if c == b'\\' && self.s.get(self.i + 1) == Some(&b'b') {
                self.i += 2;
                segs.push(Seg::WordB);
                continue;
            }
            let mask = self.class_atom()?;
            let (min, max) = self.quant();
            let single = (0..256).filter(|&x| mask[x]).collect::<Vec<_>>();
            if min == 1 && max == 1 && single.len() == 1 {
                let b = single[0] as u8;
                if let Some(Seg::Lit(v)) = segs.last_mut() {
                    v.push(b);
                } else {
                    segs.push(Seg::Lit(vec![b]));
                }
            } else {
                segs.push(Seg::Class { mask: Box::new(mask), min, max });
            }
        }
        Ok((segs, anch_start, anch_end))
    }
}

fn parse(pat: &str) -> Result<(Vec<Vec<Seg>>, bool, bool), String> {
    // strip one optional outer group `(...)` with no inner groups (a common alternation wrapper)
    let trimmed = pat
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .filter(|s| !s.contains('('))
        .unwrap_or(pat);
    let mut p = P { s: trimmed.as_bytes(), i: 0 };
    let mut alts = Vec::new();
    let (mut as0, mut ae0) = (false, false);
    loop {
        let (segs, a, e) = p.alt()?;
        as0 |= a;
        ae0 |= e;
        alts.push(segs);
        if p.peek() == Some(b'|') {
            p.i += 1;
        } else {
            break;
        }
    }
    Ok((alts, as0, ae0))
}

/// match a linear segment program at `pos`; return the end offset of the (greedy) match.
fn match_segs(segs: &[Seg], hay: &[u8], pos: usize) -> Option<usize> {
    fn go(segs: &[Seg], si: usize, hay: &[u8], pos: usize) -> Option<usize> {
        if si == segs.len() {
            return Some(pos);
        }
        match &segs[si] {
            Seg::Lit(v) => {
                if pos + v.len() <= hay.len() && &hay[pos..pos + v.len()] == v.as_slice() {
                    go(segs, si + 1, hay, pos + v.len())
                } else {
                    None
                }
            }
            Seg::WordB => {
                let before = pos > 0 && is_word(hay[pos - 1]);
                let after = pos < hay.len() && is_word(hay[pos]);
                if before == after {
                    None
                } else {
                    go(segs, si + 1, hay, pos)
                }
            }
            Seg::Class { mask, min, max } => {
                let mut avail = 0usize;
                while pos + avail < hay.len() && mask[hay[pos + avail] as usize] {
                    avail += 1;
                    if avail == *max {
                        break;
                    }
                }
                if avail < *min {
                    return None;
                }
                let mut take = avail;
                loop {
                    if let Some(end) = go(segs, si + 1, hay, pos + take) {
                        return Some(end);
                    }
                    if take == *min {
                        return None;
                    }
                    take -= 1;
                }
            }
        }
    }
    go(segs, 0, hay, pos)
}

impl Regex {
    /// Compile a pattern (the `regex::Regex::new` shape). Returns `Err` only on a malformed pattern.
    pub fn new(pat: &str) -> Result<Regex, String> {
        let (alts, anchored_start, anchored_end) = parse(pat)?;
        let mut lit_prefixes: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut class_alts: Vec<usize> = Vec::new();
        let mut class_first = Box::new([false; 256]);
        let mut class_dispatch: Vec<Vec<usize>> = vec![Vec::new(); 256];
        for (ai, segs) in alts.iter().enumerate() {
            // a clean literal prefix rides the membership hash; everything else is class-dispatched
            // over its full first-byte set (which looks past optional leading segs).
            if let Some(Seg::Lit(v)) = lead_idx(segs).map(|li| &segs[li]) {
                lit_prefixes.push((ai, v.clone()));
            } else {
                class_alts.push(ai);
                let fm = first_byte_mask(segs);
                for b in 0..256 {
                    if fm[b] {
                        class_first[b] = true;
                        class_dispatch[b].push(ai);
                    }
                }
            }
        }
        let k = lit_prefixes.iter().map(|(_, v)| v.len()).min().unwrap_or(1).clamp(1, 8);
        let kmask = if k >= 8 { u64::MAX } else { (1u64 << (8 * k)) - 1 };
        let lit_bits = 18u32; // 256 Kbit = 32 KB seen-table
        let mut lit_seen = vec![0u64; (1usize << lit_bits) / 64];
        let mut lit_map: std::collections::HashMap<u64, Vec<usize>> = std::collections::HashMap::new();
        for (ai, v) in &lit_prefixes {
            let mut pre = [0u8; 8];
            pre[..k].copy_from_slice(&v[..k]);
            let w = u64::from_le_bytes(pre) & kmask;
            let s = (w.wrapping_mul(C) >> (64 - lit_bits)) as usize;
            lit_seen[s >> 6] |= 1u64 << (s & 63);
            lit_map.entry(w).or_default().push(*ai);
        }
        let has_lit = !lit_prefixes.is_empty();
        let has_class = !class_alts.is_empty();
        // the union prefilter: a literal alt can only start at its first byte; a class alt only where
        // class_first allows. Their union is every byte that could begin ANY alternative.
        let mut first_byte = Box::new([false; 256]);
        let mut lit_first = Box::new([false; 256]);
        for (_, v) in &lit_prefixes {
            if let Some(&b0) = v.first() {
                first_byte[b0 as usize] = true;
                lit_first[b0 as usize] = true;
            }
        }
        for b in 0..256 {
            if class_first[b] {
                first_byte[b] = true;
            }
        }
        let pure_lit: Vec<Option<Vec<u8>>> = alts
            .iter()
            .map(|segs| match segs.first() {
                Some(Seg::Lit(v)) if segs.len() == 1 => Some(v.clone()),
                _ => None,
            })
            .collect();
        Ok(Regex {
            alts,
            k,
            lit_bits,
            lit_seen,
            lit_map,
            has_lit,
            class_first,
            class_dispatch,
            has_class,
            pure_lit,
            first_byte,
            lit_first,
            anchored_start,
            anchored_end,
            src: pat.to_string(),
        })
    }

    /// The per-position step: the longest match starting exactly at `i`, or None.
    #[inline]
    fn match_at(&self, hay: &[u8], i: usize, n: usize, kmask: u64, shift: u32) -> Option<usize> {
        let mut best: Option<usize> = None;
        if self.has_lit && i + self.k <= n {
            let w = window(hay, i, kmask);
            let s = (w.wrapping_mul(C) >> shift) as usize;
            if self.lit_seen[s >> 6] & (1u64 << (s & 63)) != 0 {
                if let Some(ais) = self.lit_map.get(&w) {
                    for &ai in ais {
                        let end = match &self.pure_lit[ai] {
                            Some(lit) if i + lit.len() <= n && &hay[i..i + lit.len()] == lit.as_slice() => {
                                Some(i + lit.len())
                            }
                            Some(_) => None,
                            None => match_segs(&self.alts[ai], hay, i),
                        };
                        if let Some(end) = end {
                            if (!self.anchored_end || end == n) && best.is_none_or(|b| end > b) {
                                best = Some(end);
                            }
                        }
                    }
                }
            }
        }
        if self.has_class && i < n && self.class_first[hay[i] as usize] {
            for &ai in &self.class_dispatch[hay[i] as usize] {
                if let Some(end) = match_segs(&self.alts[ai], hay, i) {
                    if (!self.anchored_end || end == n) && best.is_none_or(|b| end > b) {
                        best = Some(end);
                    }
                }
            }
        }
        best
    }

    #[must_use]
    pub fn is_match(&self, hay: &[u8]) -> bool {
        self.find(hay).is_some()
    }

    /// Leftmost match (the `regex` default semantics).
    #[must_use]
    pub fn find(&self, hay: &[u8]) -> Option<Match> {
        let n = hay.len();
        let kmask = if self.k >= 8 { u64::MAX } else { (1u64 << (8 * self.k)) - 1 };
        let shift = 64 - self.lit_bits;
        let mut i = 0;
        while i <= n {
            if self.anchored_start && i != 0 {
                break;
            }
            if let Some(end) = self.match_at(hay, i, n, kmask, shift) {
                return Some(Match { start: i, end });
            }
            i += 1;
        }
        None
    }

    /// All non-overlapping leftmost matches (the `regex::find_iter` shape) — one pass, jump past each.
    #[must_use]
    pub fn find_iter(&self, hay: &[u8]) -> Vec<Match> {
        let mut out = Vec::new();
        let n = hay.len();
        let kmask = if self.k >= 8 { u64::MAX } else { (1u64 << (8 * self.k)) - 1 };
        let shift = 64 - self.lit_bits;

        // pure-literal hot loop (the tightest membership form)
        if self.has_lit && !self.has_class && !self.anchored_start && !self.anchored_end {
            let mut i = 0;
            while i + self.k <= n {
                let w = window(hay, i, kmask);
                let s = (w.wrapping_mul(C) >> shift) as usize;
                if self.lit_seen[s >> 6] & (1u64 << (s & 63)) != 0 {
                    if let Some(ais) = self.lit_map.get(&w) {
                        let mut best = 0usize;
                        for &ai in ais {
                            match &self.pure_lit[ai] {
                                Some(lit)
                                    if lit.len() > best
                                        && i + lit.len() <= n
                                        && &hay[i..i + lit.len()] == lit.as_slice() =>
                                {
                                    best = lit.len();
                                }
                                Some(_) => {}
                                None => {
                                    if let Some(end) = match_segs(&self.alts[ai], hay, i) {
                                        if end - i > best {
                                            best = end - i;
                                        }
                                    }
                                }
                            }
                        }
                        if best > 0 {
                            out.push(Match { start: i, end: i + best });
                            i += best;
                            continue;
                        }
                    }
                }
                i += 1;
            }
            return out;
        }

        // pure-class hot loop (the stateless class GET)
        if self.has_class && !self.has_lit && !self.anchored_start && !self.anchored_end {
            let mut i = 0;
            while i < n {
                if self.class_first[hay[i] as usize] {
                    let mut best = 0usize;
                    for &ai in &self.class_dispatch[hay[i] as usize] {
                        if let Some(end) = match_segs(&self.alts[ai], hay, i) {
                            if end - i > best {
                                best = end - i;
                            }
                        }
                    }
                    if best > 0 {
                        out.push(Match { start: i, end: i + best });
                        i += best;
                        continue;
                    }
                }
                i += 1;
            }
            return out;
        }

        // general loop (mixed lit+class, or anchored)
        let mut i = 0;
        while i <= n {
            if self.anchored_start && i != 0 {
                break;
            }
            if let Some(end) = self.match_at(hay, i, n, kmask, shift) {
                out.push(Match { start: i, end });
                i = if end > i { end } else { i + 1 };
                continue;
            }
            i += 1;
        }
        out
    }

    /// Every match of every alternative, each **tagged with its alternative index** — ONE walk.
    ///
    /// Where [`find_iter`](Self::find_iter) is type-blind (leftmost, non-overlapping, the longest
    /// alt wins and the rest are lost), this is the dispatch form: at each position the *same*
    /// membership GET (`lit_seen`/`lit_map`) and class GET fire once, and **every** alternative that
    /// matches there is emitted with its index — so one combined pattern over N recognizers replaces
    /// N separate scans, the prose touched once (the streaming law: read each flaw at its coordinate,
    /// never re-scan the rest). The caller maps the index → entity type / validator (the dense-array
    /// dispatch, `HashTrinity.lean`'s B/Map face on an array carrier).
    ///
    /// `true` if `b` could start some alternative — the union prefilter (the NB membership face).
    /// A byte not here begins no match, so a sweep advances past it with one array read, no hash.
    #[must_use]
    #[inline]
    pub fn may_start(&self, b: u8) -> bool {
        self.first_byte[b as usize]
    }

    /// **The per-position step** — push every alternative matching exactly at `i` as `(end, alt)`.
    /// The tagged sweep's core, exposed so a caller can FUSE the engine's membership GET with its
    /// own byte-parsers in ONE walk (the web sweep: one node, all recognizers dispatched at once).
    /// The literal hash is gated by `lit_first`, so a digit position pays no hash when the only
    /// literals start with letters. Returns the longest match end seen (for a caller that jumps).
    pub fn matches_at(&self, hay: &[u8], i: usize, out: &mut Vec<(usize, usize)>) -> usize {
        let n = hay.len();
        let mut maxend = i;
        if self.has_lit && i + self.k <= n && self.lit_first[hay[i] as usize] {
            let kmask = if self.k >= 8 { u64::MAX } else { (1u64 << (8 * self.k)) - 1 };
            let w = window(hay, i, kmask);
            let s = (w.wrapping_mul(C) >> (64 - self.lit_bits)) as usize;
            if self.lit_seen[s >> 6] & (1u64 << (s & 63)) != 0 {
                if let Some(ais) = self.lit_map.get(&w) {
                    for &ai in ais {
                        let end = match &self.pure_lit[ai] {
                            Some(lit)
                                if i + lit.len() <= n && &hay[i..i + lit.len()] == lit.as_slice() =>
                            {
                                Some(i + lit.len())
                            }
                            Some(_) => None,
                            None => match_segs(&self.alts[ai], hay, i),
                        };
                        if let Some(end) = end {
                            if !self.anchored_end || end == n {
                                out.push((end, ai));
                                maxend = maxend.max(end);
                            }
                        }
                    }
                }
            }
        }
        if self.has_class && i < n && self.class_first[hay[i] as usize] {
            for &ai in &self.class_dispatch[hay[i] as usize] {
                if let Some(end) = match_segs(&self.alts[ai], hay, i) {
                    if !self.anchored_end || end == n {
                        out.push((end, ai));
                        maxend = maxend.max(end);
                    }
                }
            }
        }
        maxend
    }

    /// At each start it emits **every** matching alternative (the overlaps the downstream merge
    /// needs), then **jumps past the longest** match — like [`find_iter`](Self::find_iter), but
    /// tagged and overlap-preserving. Every supported alternative is `\b`-anchored or literal-led, so
    /// nothing starts inside a matched token: jumping past the longest is the faithful union of the
    /// per-alternative `find_iter`s, and it skips dense runs at one match per run, not one per byte.
    #[must_use]
    pub fn find_iter_tagged(&self, hay: &[u8]) -> Vec<(Match, usize)> {
        let mut out = Vec::new();
        let mut buf = Vec::new();
        let n = hay.len();
        let mut i = 0;
        while i < n {
            if self.anchored_start && i != 0 {
                break;
            }
            // certify the rest cheaply: a byte that starts no alternative is skipped with one bool
            // read, never a hash (the streaming law — the prose is the rest, touched once, O(1)).
            if !self.first_byte[hay[i] as usize] {
                i += 1;
                continue;
            }
            buf.clear();
            let maxend = self.matches_at(hay, i, &mut buf);
            for &(end, ai) in &buf {
                out.push((Match { start: i, end }, ai));
            }
            // jump past the longest match at this start (one match per run, not one per byte).
            i = if !buf.is_empty() && maxend > i { maxend } else { i + 1 };
        }
        out
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.src
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn spans(pat: &str, hay: &str) -> Vec<(usize, usize)> {
        Regex::new(pat).unwrap().find_iter(hay.as_bytes()).iter().map(|m| (m.start, m.end)).collect()
    }

    #[test]
    fn literal_alternation() {
        assert_eq!(spans("error|warning", "a warning and an error"), vec![(2, 9), (17, 22)]);
    }

    #[test]
    fn class_quantifier_and_boundary() {
        assert_eq!(spans(r"\b\d{6,18}\b", "id 123456 x 12345"), vec![(3, 9)]);
        assert_eq!(spans(r"[a-f0-9]{32}", "d41d8cd98f00b204e9800998ecf8427e!"), vec![(0, 32)]);
    }

    #[test]
    fn lit_prefix_then_class() {
        // the dominant secret-key shape: a literal prefix then a bounded class run
        assert_eq!(
            spans(r"sk-ant-[A-Za-z0-9\-]{20,}", "k sk-ant-api03-AAAAAAAAAAAAAAAAAAAA z"),
            vec![(2, 35)]
        );
    }

    #[test]
    fn tagged_dispatch_keeps_alt_index_and_all_overlaps() {
        // one combined pattern, three alternatives — the index is the join order (the dispatch key).
        // The `sk-` classes include `-` (as the real Anthropic/OpenAI patterns do), so both span the
        // whole `sk-ant-abc123` and the overlap is genuine.
        let re =
            Regex::new(r"\bAKIA[A-Z0-9]{6}\b|\bsk-[a-z0-9\-]{6,}|\bsk-ant-[a-z0-9\-]{6,}").unwrap();
        let hay = b"id AKIA12CD34 key sk-ant-abc123 end";
        let tagged = re.find_iter_tagged(hay);
        // AKIA... -> alt 0
        assert!(tagged.iter().any(|(m, a)| *a == 0 && m.start == 3));
        // sk-ant-abc123 matches BOTH alt 1 (sk-) and alt 2 (sk-ant-) — the overlap is preserved,
        // not collapsed to the longest. Downstream merge resolves it; the dispatch must see both.
        assert!(tagged.iter().any(|(m, a)| *a == 1 && m.start == 18));
        assert!(tagged.iter().any(|(m, a)| *a == 2 && m.start == 18));
    }
}

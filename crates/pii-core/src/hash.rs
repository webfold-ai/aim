//! THE ONE OPERATION + THE TRINITY OF MERGES — `HashTrinity.lean` made code.
//!
//! Vendored verbatim from the Sanguine framework (`income/collapse_core/src/hash.rs`,
//! `proof/Substrate/Algebra/HashTrinity.lean`): there is one data structure (the
//! dictionary-as-applicative) and one operation, `insert_with f` — the merge `f` is the only
//! freedom (`merge_is_the_only_freedom`). The argument order is the theorem's:
//! `get_insertWith_self : get (insertWith f k v m) k = f v (m k)` — **f(new, old)**.
//!
//! The four faces, and ONLY these (anything else is the zoo):
//!   NB  (0)  `set_merge`/`first_merge` — idempotent           → Set
//!   B   (1)  `map_merge`               — replace              → Map
//!   B/U (/)  `acc_merge_*`             — a monoid (+/max/min)  → Accumulator
//!   4th      `graph_merge`             — link (V = Vec<edge>)  → Graph
//!
//! THE LAW OF EXCLUSIVITY: every piece of STATE is one of the four faces and every state update
//! goes through `insert_with`. Iteration exists only as the fold that drives merges; ordering
//! goes through the ordered table (`OMap`), never a sort call. Ad-hoc mutable locals (flags,
//! trackers, pushes, sorts) are the zoo.
//!
//! CARRIER NOTE (dense keys). A table whose keys are dense `0..n` ids is the SAME dictionary face
//! on an array carrier (`Vec` indexed by id). Hashing a dense id buys nothing and costs ~5× on
//! hot paths (measured). The face is the law; the carrier is data — pick the array when the key
//! domain is dense, the hash table when it is sparse.

// Vendored verbatim from the framework; the concrete `HMap`/`&Vec` API mirrors the Lean
// `HashTrinity` signatures exactly, so the carrier types are deliberate, not generic.
#![allow(clippy::implicit_hasher, clippy::ptr_arg)]

use std::collections::btree_map::Entry as OEntry;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

pub type HMap<K, V> = HashMap<K, V>;
/// The ordered table — the one add-on; same operation, ordered key walk.
pub type OMap<K, V> = BTreeMap<K, V>;

/// The one operation: update `k` by merging the new value with the old via `f`. `f(new, old)`.
pub fn insert_with<K: Eq + Hash, V>(map: &mut HMap<K, V>, k: K, v: V, f: impl FnOnce(V, &V) -> V) {
    match map.entry(k) {
        Entry::Occupied(mut e) => {
            let merged = f(v, e.get());
            *e.get_mut() = merged;
        }
        Entry::Vacant(e) => {
            e.insert(v);
        }
    }
}

/// The one operation at the ordered table — identical semantics.
pub fn insert_with_ord<K: Ord, V>(map: &mut OMap<K, V>, k: K, v: V, f: impl FnOnce(V, &V) -> V) {
    match map.entry(k) {
        OEntry::Occupied(mut e) => {
            let merged = f(v, e.get());
            *e.get_mut() = merged;
        }
        OEntry::Vacant(e) => {
            e.insert(v);
        }
    }
}

/// NB (0): the idempotent merge — once in, in. → Set.
pub fn set_merge(new: bool, old: &bool) -> bool {
    new || *old
}

/// NB (0), at any carrier: first write wins (idempotent on the key — once in, in). The
/// interning/dedup face: a key's value never changes after first sight.
pub fn first_merge<A: Clone>(_new: A, old: &A) -> A {
    old.clone()
}

/// B (1): replace — take the new value (last write wins). → Map.
pub fn map_merge<A>(new: A, _old: &A) -> A {
    new
}

/// B/U (/): the monoid merge, additive face. → Accumulator.
pub fn acc_merge_add<A: Copy + std::ops::Add<Output = A>>(new: A, old: &A) -> A {
    *old + new
}

/// B/U (/): the monoid merge, max face. → Accumulator.
pub fn acc_merge_max<A: Copy + PartialOrd>(new: A, old: &A) -> A {
    if new > *old {
        new
    } else {
        *old
    }
}

/// B/U (/): the monoid merge, min face. → Accumulator.
pub fn acc_merge_min<A: Copy + PartialOrd>(new: A, old: &A) -> A {
    if new < *old {
        new
    } else {
        *old
    }
}

/// The 4th: the `/` on the keys — V = Vec of links, merge = ++. → Graph.
pub fn graph_merge<E: Clone>(new: Vec<E>, old: &Vec<E>) -> Vec<E> {
    let mut v = old.clone();
    v.extend(new);
    v
}

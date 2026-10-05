// AENEAS-FRIENDLY MIRROR of generator.rs.
// This file is a stripped, RNG-free, IO-free shape of the Generator
// in src/generator.rs — same field names and method shapes, but every
// method body is replaced by a deterministic, aeneas-translatable
// arithmetic expression.
//
// Why: aeneas's full-crate translation of src/generator.rs would require
// translating `rand` and `rand_chacha` (heavy FFI + SIMD intrinsics that
// aeneas cannot lower today). The shape of the type is what matters for
// formal verification of the contract — the byte stream produced by
// `rand::StdRng` is opaque to the contract. See NOTICES and
// song/Song/S3Chaos.lean for the hand-written Lean model that proves
// the byte-stability invariants on top of this shape.

#[derive(Clone, Copy)]
pub struct Generator {
    pub min_singlepart_data_size: u32,
    pub max_singlepart_data_size: u32,
    pub min_multipart_data_part_size: u32,
    pub max_multipart_data_part_size: u32,
    pub min_number_of_parts: u32,
    pub max_number_of_parts: u32,
}

impl Generator {
    pub fn defaults() -> Self {
        Self {
            min_singlepart_data_size: 5_000_000,
            max_singlepart_data_size: 20_000_000,
            min_multipart_data_part_size: 5_400_000,
            max_multipart_data_part_size: 7_000_000,
            min_number_of_parts: 2,
            max_number_of_parts: 8,
        }
    }

    /// Mirrors `Generator::single_data`: scalar length, then a fixed
    /// constant byte. The real version returns random bytes; the contract
    /// we prove in Lean is the size bound, not the byte values.
    pub fn single_size(&self) -> u32 {
        self.min_singlepart_data_size
    }

    /// Mirrors `Generator::multipart_data`: sum of part sizes. The real
    /// version uses RNG; the contract is the bound on the total size.
    pub fn multipart_total_size(&self, parts: u32) -> u32 {
        parts * self.min_multipart_data_part_size
    }
}

fn main() {
    let g = Generator::defaults();
    let s = g.single_size();
    let t = g.multipart_total_size(g.min_number_of_parts);
    println!("single={s} multipart_min={t}");
}

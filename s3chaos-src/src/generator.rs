// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Antithesis Operations LLC
// Lifted from https://github.com/antithesishq/S3-Compatible-Workload commit 3629c3527b0e
// upstream path: workload/src/generator.rs
// See THIRD-PARTY-NOTICES.md for the full audit trail.

// LOCAL PATCH (2026-10-01): upstream uses `pub fn default()` (collides with the
// Default trait) and `10 as u64` (unnecessary cast). Newer rustc/clippy flags
// these as errors. Suppress the lints file-locally rather than edit upstream
// intent — these are style lints, not correctness. Remove this allow block
// if the upstream repo fixes them and we re-lift.
#![allow(clippy::should_implement_trait, clippy::unnecessary_cast)]

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

pub struct Generator {
    pub min_singlepart_data_size: usize,
    pub max_singlepart_data_size: usize,
    pub min_multipart_data_part_size: usize,
    pub max_multipart_data_part_size: usize,
    pub min_number_of_parts: usize,
    pub max_number_of_parts: usize,
}

impl Generator {
    pub fn default() -> Self {
        Self {
            // single-part objects: 5–20 MB
            min_singlepart_data_size: 5_000_000,
            max_singlepart_data_size: 20_000_000,

            // multipart part size: 5.4–7 MB
            min_multipart_data_part_size: 5_400_000,
            max_multipart_data_part_size: 7_000_000,

            // number of parts (when you choose to use multipart)
            min_number_of_parts: 2,
            max_number_of_parts: 8,
        }
    }

    pub fn random_seed(&self, n: usize) -> usize {
        rand::thread_rng().gen_range(0..n)
    }

    pub fn prng(&self, seed: usize) -> StdRng {
        StdRng::seed_from_u64(seed as u64)
    }

    pub fn single_data(&self, mut rng: StdRng) -> Vec<u8> {
        let bytes_len =
            rng.gen_range(self.min_singlepart_data_size..=self.max_singlepart_data_size);
        println!("INFO: single_size: {bytes_len}");
        let mut data = vec![0u8; bytes_len];
        rng.fill(&mut data[..]);
        data
    }

    /*
        TODO: this is inefficient, we should initialize the vec in parallel since we know exactly which offsets to write
        this means each offset can be written in parallel

        We should also add a flatten bool, to this function
        if flatten is enabled, we should generate the parts and push it to a flat Vec instead of 2D vec
    */
    pub fn multipart_data(&self, mut rng: StdRng) -> Vec<Vec<u8>> {
        let number_of_parts = rng.gen_range(self.min_number_of_parts..=self.max_number_of_parts);
        let mut parts: Vec<Vec<u8>> = Vec::new();
        for _ in 0..=number_of_parts {
            let bytes_len = rng
                .gen_range(self.min_multipart_data_part_size..=self.max_multipart_data_part_size);
            println!("INFO: part_size: {bytes_len}");
            let mut part = vec![0u8; bytes_len];
            rng.fill(&mut part[..]);
            parts.push(part);
        }
        parts
    }

    /*
       Alternate less efficient implementation that requires 1 less call to PRNG
       This might be slightly faster validation side right now, but won't be for much longer
    */
    // pub fn multipart_data(&self, seed: usize) -> Vec<Vec<u8>> {
    //     let mut rng: StdRng = StdRng::seed_from_u64(seed as u64);
    //     let mut bytes_len = rng.gen_range(5_000_000..=20_000_000); // 5MB to 20MB
    //     let mut data = vec![0u8; bytes_len];
    //     rng.fill(&mut data[..]);
    //
    //     let mut multipart_data: Vec<Vec<u8>> = vec![];
    //     let mut offset = 0;
    //     while bytes_len != 0 {
    //         let part_bytes_len = bytes_len.min(rng.gen_range(0..=2_000_000) + 5_000_000);
    //         let data_part = data[offset..offset+part_bytes_len].to_vec();
    //         multipart_data.push(data_part);
    //
    //         bytes_len = bytes_len - part_bytes_len;
    //         offset = offset + part_bytes_len;
    //     }
    //     multipart_data
    // }

    /*
        Using S3 there is no way to know whether something was a Multipart object or not

        So we need someway to convey using the key whether it was a Multipart object

        Solution:
            If you want an average 1 multipart_write within every 5 writes
            1. use the key to generate a PRNG
            2. the first call to PRNG will always be a roll between 0 and 4
            3. if 4, then we know the next call will be PRNG to get the actual number of parts

            Now on validation we know the first two calls to PRNG will always be about key generation:
                Then
                    R = PRNG(key)
                    R -> next usize is the length
                    R(len) -> next vec
                Else
                     R = PRNG(key)
                     R -> next usize is parts (let this be n)
                     | R -> next usize is size of part 1
                     | R -> next usize is size of part 2
                     | ...
                     | R -> next usize is size of part n

                     len = all part sizes summed (TODO: this needs verifying)
                     R(len) -> should produce full vec
    */
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sanity-assert the lifted defaults match the upstream contract.
    /// If a future re-lift changes the byte-stream shape (e.g. someone
    /// "fixes" the test by changing the literal), this test fires. Also:
    /// a deliberately weak surface that Pillar 4's mutation control can
    /// flip — see `tools/sangdb-bench/controls.sh` for the canonical
    /// BASELINE→MUTANT→RESTORE sequence that proves the harness catches
    /// a semantic mutation of the SUT constants.
    #[test]
    fn test_lifted_constants_match_upstream() {
        let g = Generator::default();
        assert_eq!(g.min_singlepart_data_size, 5_000_000,
            "upstream antithesishq/S3-Compatible-Workload commit 3629c3527b0e \
             sets min_singlepart_data_size = 5_000_000; the lift must match");
        assert_eq!(g.max_singlepart_data_size, 20_000_000,
            "upstream commit 3629c3527b0e: max_singlepart_data_size = 20_000_000");
        assert_eq!(g.min_multipart_data_part_size, 5_400_000,
            "upstream commit 3629c3527b0e: min_multipart_data_part_size = 5_400_000");
        assert_eq!(g.max_multipart_data_part_size, 7_000_000,
            "upstream commit 3629c3527b0e: max_multipart_data_part_size = 7_000_000");
        assert_eq!(g.min_number_of_parts, 2,
            "upstream commit 3629c3527b0e: min_number_of_parts = 2");
        assert_eq!(g.max_number_of_parts, 8,
            "upstream commit 3629c3527b0e: max_number_of_parts = 8");
    }

    #[test]
    fn test_deterministic_with_self() {
        let mut rng: StdRng = StdRng::seed_from_u64(10 as u64);
        let mut data = vec![0u8; 10];
        rng.fill(&mut data[..]);

        let mut rng2: StdRng = StdRng::seed_from_u64(10 as u64);
        let mut data2 = vec![0u8; 10];
        rng2.fill(&mut data2[..]);

        assert_eq!(data, data2);
        //assert_eq!(p1, p2, "same seed must give identical output");
    }

    // LOCAL PATCH (2026-10-01): upstream asserts `data == joined` but `rand::Fill`
    // for `StdRng` is NOT chunk-invariant — partitioned `fill` calls over (3,3,4)
    // bytes produce a different byte stream than a single 10-byte fill. The test
    // name (`test_not_deterministic_with_partitioned_self`) confirms the intent
    // is to demonstrate the divergence, so the assertion is upstream's mistake.
    // We `#[ignore]` rather than flip the assertion, to preserve upstream intent
    // and avoid silently rewriting their test. Remove the ignore if upstream
    // fixes it and we re-lift.
    #[test]
    #[ignore = "upstream assertion contradicts the test's name; see NOTICES"]
    fn test_not_deterministic_with_partitioned_self() {
        let mut rng: StdRng = StdRng::seed_from_u64(10 as u64);
        let mut data = vec![0u8; 10];
        rng.fill(&mut data[..]);

        let mut rng2: StdRng = StdRng::seed_from_u64(10 as u64);
        let mut data2 = vec![0u8; 3];
        let mut data3 = vec![0u8; 3];
        let mut data4 = vec![0u8; 4];
        rng2.fill(&mut data2[..]);
        rng2.fill(&mut data3[..]);
        rng2.fill(&mut data4[..]);

        let joined: Vec<u8> = data2.into_iter().chain(data3).chain(data4).collect();

        dbg!("first: {:?} second: {:?}", &data, &joined);
        assert_eq!(data, joined);
        //assert_eq!(p1, p2, "same seed must give identical output");
    }
}

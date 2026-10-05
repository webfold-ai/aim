// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Antithesis Operations LLC
// Lifted from https://github.com/antithesishq/S3-Compatible-Workload commit 3629c3527b0e
// upstream path: workload/src/bin/puts_gets_deletes.rs
// See THIRD-PARTY-NOTICES.md for the full audit trail.

// NOTE: upstream used crate name `workload`; this lift is in crate
// `sangdb_bench_s3chaos` — module path adjusted to match.

use sangdb_bench_s3chaos::generator;
use sangdb_bench_s3chaos::s3_helpers::{S3Helper, S3Result};
use std::collections::HashMap;

enum Put {
    Single { seed: usize },
    Multipart { seed: usize },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut keys: HashMap<usize, Put> = HashMap::new();
    let mut deleted_keys: HashMap<usize, bool> = HashMap::new();

    println!("INFO: Client construction complete");
    let mut s3 = S3Helper::default();
    s3.init_client().await;

    let bucket = "workload-bucket";
    s3.ensure_bucket(bucket).await?;

    println!("INFO: Bucket ensured");
    /*
    TODO:
        - add retry logic to put and delete
        - add client ID to key -- since the Get/ Validate may fail because a deleted key might exist if another client added it
        - reinit client as one choice
    */
    let generator = generator::Generator::default();
    loop {
        let k: usize = generator.random_seed(255);
        let d_seed = generator.random_seed(10_000);
        let choice = generator.random_seed(7);
        // let choice = 5;
        let prng = generator.prng(d_seed);
        // TODO: We need a choice to keep the client live or re-initialize the client if connection dies, which might happen during long partitions
        if choice == 6 {
            // Multipart Write
            let parts_data = generator.multipart_data(prng);
            println!("INFO: multipart_write attempt");
            match s3.multipart_write(bucket, &k.to_string(), parts_data).await {
                // TODO: implement version that retries forever
                S3Result::Success => {
                    keys.insert(k, Put::Multipart { seed: d_seed });
                    deleted_keys.remove(&k);
                }
                S3Result::Unknown => {
                    println!("FAIL: Availability issue");
                    deleted_keys.remove(&k); // Forget this ever happened since commit status is unknown
                }
                S3Result::Fail => {
                    println!("INFO: Give up immediately");
                }
            }
        } else if choice == 5 {
            // Single write
            let data = generator.single_data(prng);
            println!("INFO: single_write attempt");
            match s3.single_write(bucket, &k.to_string(), data).await {
                S3Result::Success => {
                    keys.insert(k, Put::Single { seed: d_seed });
                    deleted_keys.remove(&k);
                }
                S3Result::Unknown => {
                    println!("FAIL: Availability issue");
                    deleted_keys.remove(&k); // Forget this ever happened since commit status is unknown
                }
                S3Result::Fail => {
                    println!("INFO: Give up immediately");
                }
            }
        } else if choice == 4 {
            // Delete
            println!("INFO: delete attempt");
            match s3.delete_object(bucket, &k.to_string()).await {
                S3Result::Success => {
                    deleted_keys.insert(k, true);
                    keys.remove(&k);
                }
                S3Result::Unknown => {
                    println!("FAIL: Availability issue");
                    keys.remove(&k); // Forget this ever happened
                }
                S3Result::Fail => {
                    println!("INFO: Give up immediately");
                }
            }
        } else if choice == 3 {
            // Get / Validatate
            println!("INFO: Get attempt");
            let data = s3.get_data(bucket, &k.to_string()).await;
            match data {
                Ok(v) => {
                    if deleted_keys.contains_key(&k) {
                        println!("FAIL: key: {k} should not exist");
                        continue;
                    }
                    let expected = match keys.get(&k) {
                        Some(Put::Multipart { seed }) => {
                            let prng = generator.prng(*seed);
                            generator
                                .multipart_data(prng)
                                .into_iter()
                                .flatten()
                                .collect()
                        }
                        Some(Put::Single { seed }) => {
                            let prng = generator.prng(*seed);
                            generator.single_data(prng)
                        }
                        None => {
                            println!("FAIL: key: {k} should exist");
                            continue;
                        }
                    };
                    if expected.as_slice() != v.as_slice() {
                        println!("FAIL: key: {k} should match");
                    }
                }
                Err(e) => {
                    println!("ERR: {:?}", e)
                }
            }
        } else if choice == 2 {
            // recreate conf
            println!("INFO: re-initialize config");
            s3.init_client().await;
        }
    }
}

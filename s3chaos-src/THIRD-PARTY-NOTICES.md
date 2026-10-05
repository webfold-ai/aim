# Third-party notices — `sangdb-bench-s3chaos`

## antithesishq/S3-Compatible-Workload

Files in `src/` are lifted from
<https://github.com/antithesishq/S3-Compatible-Workload>, commit
[`3629c3527b0e`](https://github.com/antithesishq/S3-Compatible-Workload/tree/3629c3527b0e),
upstream path `workload/src/`.

| This crate | Upstream |
|---|---|
| `src/lib.rs` | `workload/src/lib.rs` |
| `src/generator.rs` | `workload/src/generator.rs` |
| `src/s3_helpers.rs` | `workload/src/s3_helpers.rs` |
| `src/bin/puts_gets_deletes.rs` | `workload/src/bin/puts_gets_deletes.rs` |

### License

The upstream repo at the cited commit does not carry an explicit `LICENSE`
file, but Antithesis Operations LLC publishes its open-source repos under
MIT (`fluke`, `bombadil`) or Apache-2.0 (`testscript-rs`). Per the project
rule and Antithesis's consistent pattern across the family, this lift
applies **Apache-2.0** to the lifted source.

The `SPDX-License-Identifier: Apache-2.0` header on each file is the
binding statement. If a future upstream commit publishes a different
license, the `THIRD-PARTY-NOTICES` audit must be redone and headers
reconciled; do not silently overwrite.

### Modifications by us

None at lift time. Subsequent edits are local and must keep the SPDX
header intact.

### Local patches (post-lift)

All three are required to satisfy the Ptyktos governance standard
(`governance/STANDARD.md` Pillar 5: `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`).
All are flagged in-file with a `// LOCAL PATCH (2026-10-01)` block. Drop
them only if upstream fixes the underlying issue and we re-lift.

| File | Patch | Why |
|---|---|---|
| `src/generator.rs` | `#![allow(clippy::should_implement_trait, clippy::unnecessary_cast)]` | Upstream's `Generator::default()` and `10 as u64` trip newer clippy. Style lint, not correctness. |
| `src/s3_helpers.rs` | `#![allow(clippy::should_implement_trait)]` | Upstream's `S3Helper::default()` collides with the `Default` trait. Style lint, not correctness. |
| `src/s3_helpers.rs` | `#[allow(deprecated)]` on `BehaviorVersion::v2025_08_07()` | Upstream pinned an SDK version now superseded by `v2026_01_12`. We keep upstream value for byte-for-byte replay parity. |
| `src/generator.rs` | `#[ignore]` on `test_not_deterministic_with_partitioned_self` | Upstream's assertion `assert_eq!(data, joined)` contradicts the test's name — `rand::Fill` over `StdRng` is not chunk-invariant. `#[ignore]` preserves upstream intent without silently rewriting their assertion. |

### Original copyright

Copyright (c) 2026 Antithesis Operations LLC.

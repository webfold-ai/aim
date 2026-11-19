# aeneas cannot lower aws-sdk-s3 types (2026-10-01)

**Severity:** medium — blocks formal verification of the S3 chaos
workload (`iotadb-bench-s3chaos`) on its actual SDK surface, but not
its shape.

**What was tried:** ran `charon rustc --preset aeneas` on the full
`iotadb-bench-s3chaos/src/s3_helpers.rs` (lifted from antithesishq/
S3-Compatible-Workload) and on `caretakerd/src/main.rs`. Both fail at
the `aws_sdk_s3::*` type boundaries:

```
error: Found type error in the output of charon
warn: Could not translate the function signature of
      'iotadb_bench_s3chaos::s3_helpers::retry_async
      because of previous error
```

The failing types are `aws_sdk_s3::error::SdkError<E, R>`,
`aws_sdk_s3::primitives::ByteStream`, `aws_sdk_s3::config::*`,
`aws_sdk_s3::Client`, and the `aws_smithy_runtime_api` family. These
involve async runtime, hyper IO, and a heavy error-type hierarchy
that aeneas's current Rust→LLBC lowering cannot reduce.

**Workaround (in place):** the `aeneas_target.rs` mirror pattern. Each
crate that needs to be aeneas-extractable carries a sibling
`src/lean/aeneas_target.rs` — a stripped, IO-free, runtime-free
mirror of the algebra the proof corpus anchors on. Concrete
applications in this wave:

- `iotadb-bench-s3chaos/src/lean/aeneas_target.rs` (Generator shape, no rand)
  → `iotadb-bench/proof/S3Chaos.lean` → `lake build` green
- `caretakerd/src/lean/aeneas_target.rs` (HMAC + ReplayGuard, no axum/tokio)
  → `webfold/proof/CaretakersHMAC.lean` → `lake build` green

The mirror is committed alongside the SDK-heavy code; the proof corpus
references the mirror, not the SDK code. When aeneas gains
aws-sdk-s3 lowering (it's on the upstream roadmap — issue tracker at
Aeneas-Org/aeneas), the mirrors can be retired in favour of the real
extraction.

**What this is NOT:** it is not a hashtrinity-level issue, it is not
a caretakers-level issue, and it is not a "the S3 chaos workload is
wrong" issue. The lifted S3 chaos code (`crates/iotadb-bench-s3chaos/
src/{generator,s3_helpers}.rs`) compiles, its tests pass under the
Ptyktos governance standard (5/5 blocking checks), and its
mutation control catches a 1-byte literal flip. The mirror is for
formal verification only.

**Filed against:** aeneas upstream (Rust→LLBC lowering for aws-sdk-s3).
When fixed, `iotadb-bench/proof/S3Chaos.lean` and `webfold/proof/
CaretakersHMAC.lean` re-extract from the real source.

**Verified by:** bash + aeneas translation pipeline, 2026-10-01.


## Additional attempts (2026-10-01, post-Wave-2)

Tried in addition to the simple-fragment attempt:
- Running `charon --start-from` on specific functions of the lifted s3_helpers.rs
  to skip the SDK types — failed: `start-from` only narrows the LLBC output, it
  doesn't change which types charon tries to lower.
- Manually stripping the lifted code to use only the `S3Helper` struct (which
  aeneas can handle) and stubbing the SDK calls — but that defeats the point
  of the lift, since the load-bearing code IS the SDK call shape.
- Confirmed the `aeneas_target.rs` mirror pattern (see caretakerd/ and
  iotadb-bench-s3chaos/) is the right shape: it's the simplest path to formal
  verification of the algorithm without dragging in the runtime.

The blocker is upstream aeneas's lack of lowering for aws-smithy-runtime /
hyper / tokio async combinators. The mirror pattern is the workaround until
upstream lands that support.

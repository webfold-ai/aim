# firecracker-storage: backing microVM sandboxes with SangStore, no V8

Worker task: `firecracker-storage` (Orately task `firecracker-storage-back-BsA2pi1JcxLuxYFV6Z1vD2`).
Branch `yokoszn/firecracker-storage`, worktree `/home/ctown/orca/workspaces/projects/firecracker-storage`.

Status of this file: **predictions written before the measurement**. Every prediction below has a
refutation rule and is marked confirmed or refuted at the end. Numbers appear only where a
measurement ran on this machine; everything else is marked V (verified from source or from the
machine), INF (inferred), or UNV (unverified).

## 0. Predictions, written before running (timestamp: see commit that adds this section)

Measured with `fcstore-bench` on a SYNTHETIC 256 MiB image over the local filesystem, release
build, compared inside one process against a baseline computed in the same run.

| # | Prediction | Refutation rule |
|---|---|---|
| P1 | At 64 KiB chunks the synthetic disk image stores at most 0.45 of its logical bytes (repeat + zero regions dedup; only unique noise is stored). | Stored/logical ratio above 0.45 refutes P1. |
| P2 | At 1 MiB chunks the same image stores at least 0.75 of its logical bytes (the repeated region is one chunk's worth of repeats, but the 64 KiB repeat unit is smaller than the chunk, so a 1 MiB chunk never repeats byte-for-byte). | Ratio below 0.75 refutes P2. |
| P3 | At 4 KiB chunks the store holds more bytes than at 64 KiB chunks on the same image, because per-chunk overhead (a 4 KiB chunk cannot amortise a 32-byte digest plus a filesystem block) and the zero region still costs whole chunks. | 4 KiB ratio below the 64 KiB ratio refutes P3. |
| P4 | Hash-and-store throughput is within a factor of 3 of a plain whole-file write of the same bytes on the same filesystem. Whole-file write of 256 MiB is 0.05 to 1.5 s; 64 KiB chunk-and-store of 256 MiB is 0.2 to 6 s. | Chunk-and-store outside 0.05x to 30x of the write time refutes P4. |
| P5 | 32 forks of a warm base, each rewriting exactly one 1 MiB chunk, add at most 32 MiB to the store (plus the manifest bytes), i.e. about 1/256th of the base per fork. | More than 40 MiB added refutes P5. |
| P6 | Restoring a chain through the chunk layer is slower than writing the whole file directly, by less than 10x, on a local filesystem. | More than 10x slower refutes P6. |

Negative control: `crates/fcstore/tests/store.rs` pins fork resolution and gc. Breaking
`Chain::resolve` so it walks root-first instead of deepest-first must fail
`a_three_deep_chain_resolves_to_the_newest_write` and nothing else.
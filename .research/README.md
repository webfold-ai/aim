# Research scratch for the firecracker-storage task

How to re-create every source this RESULT.md cites.

- `.research/fc/` (not committed, 48 MB) is the Firecracker `main` tarball:

  ```
  curl -sSL -o fc.tar.gz https://codeload.github.com/firecracker-microvm/firecracker/tar.gz/refs/heads/main
  mkdir -p src && tar xzf fc.tar.gz -C src --strip-components=1
  ```

  Read at 2026-10-05, latest release `v1.17.0` (2026-09-10). The file and line citations in
  RESULT.md section 2 all resolve in that tree.

- `.research/e2b-tree.json` (not committed) is `GET /repos/e2b-dev/infra/git/trees/main?recursive=1`
  (follow the redirect to `repositories/677083126`). It is what shows that the Firecracker runtime
  is not in that repository and that a `filesystem_only` snapshot kind is.

- `bench-run1.txt`, `bench-run2.txt`, `bench-run3.txt` are the three raw runs of the SYNTHETIC
  measurement in RESULT.md section 6:

  ```
  cargo-slot build --manifest-path crates/fcstore/Cargo.toml -j4 --release --bin fcstore-bench
  fcstore-bench 256 .research/bench-data
  ```

  The binary is written to the shared cargo target dir, not into this worktree. The 708 MB of
  benchmark data it produces is deleted afterwards.

- `cargo-test.log`, `cargo-test2.log`, `negative-control.log` are cargo runs (gitignored by the
  repository's `*.log` rule): the clean run, the clean clippy plus test run, and the negative
  control in which `Chain::resolve` was made to walk root-first and two tests failed.

- `lib.rs.good` is a copy of `crates/fcstore/src/lib.rs` taken before the negative-control patch,
  used to restore the file afterwards.
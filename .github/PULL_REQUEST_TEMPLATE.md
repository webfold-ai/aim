<!-- Thanks for the patch. Keep the PR focused — one logical change. -->

## What

<!-- One-line summary of the change. -->

## Why

<!-- The user-visible problem this solves. Link the issue if there is one. -->

## Test plan

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- [ ] `cargo test --workspace --all-features`
- [ ] `cargo deny check`
- [ ] If a new detector or label: positive + negative + boundary tests added
- [ ] If the wire contract changed: `openapi.yaml` updated
- [ ] If user-visible: `README.md` / `CHANGELOG.md` updated

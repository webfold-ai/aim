//! `aim-server` library face — exposes the axum router + handlers
//! so integration tests can exercise routes without booting the
//! binary. The binary entry point lives in `main.rs` and re-imports
//! these modules.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod handlers;
pub mod router;

pub use router::{router, AppState};

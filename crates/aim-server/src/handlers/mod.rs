//! Axum handler functions split per route. The router crate composes
//! them into the full service.

pub mod health;
pub mod issue;
pub mod verify;

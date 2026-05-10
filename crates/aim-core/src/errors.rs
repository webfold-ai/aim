//! AIM-core error type. All public surfaces return `Result<_, CoreError>`.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid key: {0}")]
    InvalidKey(String),
    #[error("signing failed: {0}")]
    Sign(String),
    #[error("JWKS construction failed: {0}")]
    Jwks(String),
    #[error("idempotency store: {0}")]
    Idempotency(String),
    #[error("invalid claim: {0}")]
    Claim(&'static str),
    #[error("malformed act chain: {0}")]
    ActChain(&'static str),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization: {0}")]
    Serde(#[from] serde_json::Error),
}

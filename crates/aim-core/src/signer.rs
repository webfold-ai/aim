//! ES256 JWT signer.
//!
//! Signs [`Claims`] into a compact JWS using `jsonwebtoken::encode`
//! with the active key from a [`KeyStore`]. The output header carries
//! `alg=ES256`, `typ=JWT`, and `kid` from the keystore's active key.

use crate::{
    claims::Claims,
    errors::CoreError,
    keystore::{KeyStore, Kid},
};
use jsonwebtoken::{Algorithm, Header};
use std::sync::Arc;

pub struct JwtSigner {
    key_store: Arc<dyn KeyStore>,
}

impl JwtSigner {
    #[must_use]
    pub fn new(key_store: Arc<dyn KeyStore>) -> Self {
        Self { key_store }
    }

    /// The `kid` of the key this signer currently signs with.
    ///
    /// # Errors
    /// Propagates `CoreError` from the underlying key store.
    pub async fn active_kid(&self) -> Result<Kid, CoreError> {
        self.key_store.active_kid().await
    }

    /// Sign the given claims into a compact JWS.
    ///
    /// # Errors
    /// - `CoreError::InvalidKey` if the keystore cannot produce an
    ///   active encoding key.
    /// - `CoreError::Sign` on cryptographic failure.
    /// - `CoreError::Claim` if the claims fail their own validation
    ///   (TTL cap, non-empty aud, etc.) — we validate before signing
    ///   so a malformed token never leaves the process.
    pub async fn sign(&self, claims: &Claims) -> Result<String, CoreError> {
        claims.validate()?;
        let (kid, encoding_key) = self.key_store.active_encoding_key().await?;
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(kid.0);
        jsonwebtoken::encode(&header, claims, &encoding_key)
            .map_err(|e| CoreError::Sign(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::FileKeyStore;
    use jsonwebtoken::{decode, DecodingKey, Validation};
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    use p256::SecretKey;
    use std::time::Duration;

    /// Write a fresh keypair into a temp dir; return (dir, pubkey PEM).
    fn temp_keystore_with_pub() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let priv_pem = sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let pub_pem = sk
            .public_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        std::fs::write(dir.path().join("k1.active.pem"), priv_pem).unwrap();
        (dir, pub_pem)
    }

    #[tokio::test]
    async fn sign_then_verify_round_trip() {
        let (dir, pub_pem) = temp_keystore_with_pub();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = JwtSigner::new(store.clone());

        let claims = Claims::new(
            "https://aim.example",
            "spiffe://x/agent/1",
            vec!["https://gateway.example".into()],
            Duration::from_secs(120),
        )
        .unwrap()
        .with_scope("hosting.read");

        let jwt = signer.sign(&claims).await.unwrap();
        // Three dot-separated segments.
        assert_eq!(jwt.split('.').count(), 3);

        // Verify against the public key.
        let decoding_key = DecodingKey::from_ec_pem(pub_pem.as_bytes()).unwrap();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.set_audience(&["https://gateway.example"]);
        validation.set_issuer(&["https://aim.example"]);
        let decoded = decode::<Claims>(&jwt, &decoding_key, &validation).unwrap();
        assert_eq!(decoded.claims.sub, "spiffe://x/agent/1");
        assert_eq!(decoded.claims.scope.as_deref(), Some("hosting.read"));
        // kid present in the header and matches the keystore.
        assert_eq!(
            decoded.header.kid.as_deref(),
            Some(store.active_kid().await.unwrap().0.as_str())
        );
    }

    #[tokio::test]
    async fn verify_fails_with_wrong_key() {
        let (dir, _pub_pem) = temp_keystore_with_pub();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = JwtSigner::new(store);

        let claims = Claims::new(
            "https://aim.example",
            "sub",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        let jwt = signer.sign(&claims).await.unwrap();

        // A different key — verification must fail.
        let other_sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let other_pub = other_sk.public_key().to_public_key_pem(LineEnding::LF).unwrap();
        let decoding_key = DecodingKey::from_ec_pem(other_pub.as_bytes()).unwrap();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.set_audience(&["https://gateway.example"]);
        validation.set_issuer(&["https://aim.example"]);
        assert!(decode::<Claims>(&jwt, &decoding_key, &validation).is_err());
    }

    #[tokio::test]
    async fn sign_rejects_invalid_claims_before_signing() {
        let (dir, _) = temp_keystore_with_pub();
        let store = Arc::new(FileKeyStore::load(dir.path()).unwrap());
        let signer = JwtSigner::new(store);

        // Manually craft a claims set that violates the TTL cap.
        let mut claims = Claims::new(
            "https://aim.example",
            "sub",
            vec!["https://gateway.example".into()],
            Duration::from_secs(60),
        )
        .unwrap();
        claims.exp = claims.iat + 9_999; // > 300s cap
        let err = signer.sign(&claims).await.unwrap_err();
        assert!(matches!(err, CoreError::Claim("ttl exceeds 300s")));
    }
}

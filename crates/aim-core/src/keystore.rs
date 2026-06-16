//! Key custody + JWKS.
//!
//! Phase 1 ships [`FileKeyStore`] (loads ES256 PEM keys from a
//! directory). Later phases add `EnvKeyStore`, `KmsKeyStore`.
//!
//! ## kid derivation
//!
//! `kid` is the RFC 7638 JWK thumbprint: base64url(SHA-256(canonical
//! JWK JSON)) where the canonical form for EC keys is
//! `{"crv":"P-256","kty":"EC","x":"...","y":"..."}` (lexically-ordered
//! members, no whitespace). This makes `kid` deterministic and
//! interoperable.
//!
//! ## Key material handling
//!
//! `p256::ecdsa::SigningKey` zeroizes on drop. The
//! `jsonwebtoken::EncodingKey` we build alongside it does NOT zeroize
//! (upstream limitation). For Phase 1 we accept this; a future
//! hardening iter can replace `jsonwebtoken::encode` with a manual
//! JWS path that signs via the zeroizing `SigningKey` directly. See
//! `docs/ROADMAP.md` § deferred.

use crate::errors::CoreError;
use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use jsonwebtoken::EncodingKey;
use p256::pkcs8::DecodePrivateKey;
use p256::SecretKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// JWKS key id. Derived from the RFC 7638 thumbprint of the public key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Kid(pub String);

/// One JSON Web Key, EC P-256 flavour (RFC 7517 §4 + RFC 7518 §6.2).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Jwk {
    pub kty: String, // "EC"
    pub crv: String, // "P-256"
    pub x: String,   // base64url, no pad
    pub y: String,   // base64url, no pad
    #[serde(rename = "use")]
    pub use_: String, // "sig"
    pub alg: String, // "ES256"
    pub kid: String,
}

/// RFC 7517 JWKS document.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Jwks {
    pub keys: Vec<Jwk>,
}

#[async_trait]
pub trait KeyStore: Send + Sync {
    /// The currently-active signing key's `kid`.
    async fn active_kid(&self) -> Result<Kid, CoreError>;

    /// The active key's `kid` plus a clonable `EncodingKey` for it.
    async fn active_encoding_key(&self) -> Result<(Kid, EncodingKey), CoreError>;

    /// JWKS document with the active key and any rotation-window
    /// predecessors. Served verbatim at `/.well-known/jwks.json`.
    async fn jwks(&self) -> Result<Jwks, CoreError>;
}

/// A single loaded key — public material + the `jsonwebtoken`
/// `EncodingKey` derived from its PEM. The original `SigningKey` is
/// kept so a future hardened signer can sign directly via the
/// zeroizing path; for Phase 1 it is unused beyond construction.
struct LoadedKey {
    kid: Kid,
    encoding_key: EncodingKey,
    jwk: Jwk,
    #[allow(dead_code)] // reserved for the hardened (zeroizing) signer path
    signing_key: p256::ecdsa::SigningKey,
}

// Manual Debug — never print key material. Only the kid + public JWK.
impl std::fmt::Debug for LoadedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedKey")
            .field("kid", &self.kid)
            .field("jwk_kid", &self.jwk.kid)
            .field("encoding_key", &"<redacted>")
            .field("signing_key", &"<redacted>")
            .finish()
    }
}

impl LoadedKey {
    /// Parse an ES256 private key from PEM bytes (PKCS#8 `BEGIN PRIVATE
    /// KEY`). SEC1 `BEGIN EC PRIVATE KEY` is also accepted as a
    /// fallback.
    fn from_pem(pem: &str) -> Result<Self, CoreError> {
        let secret: SecretKey = SecretKey::from_pkcs8_pem(pem)
            .or_else(|_| SecretKey::from_sec1_pem(pem))
            .map_err(|e| CoreError::InvalidKey(format!("not a P-256 PEM private key: {e}")))?;

        let encoding_key = EncodingKey::from_ec_pem(pem.as_bytes())
            .map_err(|e| CoreError::InvalidKey(format!("jsonwebtoken rejected PEM: {e}")))?;

        let signing_key = p256::ecdsa::SigningKey::from(&secret);
        let verifying_key = signing_key.verifying_key();
        let point = verifying_key.to_encoded_point(false); // uncompressed: 0x04 || X(32) || Y(32)
        let bytes = point.as_bytes();
        if bytes.len() != 65 || bytes[0] != 0x04 {
            return Err(CoreError::InvalidKey("unexpected EC point encoding".into()));
        }
        let x = URL_SAFE_NO_PAD.encode(&bytes[1..33]);
        let y = URL_SAFE_NO_PAD.encode(&bytes[33..65]);

        let kid = Kid(rfc7638_thumbprint(&x, &y));

        let jwk = Jwk {
            kty: "EC".into(),
            crv: "P-256".into(),
            x,
            y,
            use_: "sig".into(),
            alg: "ES256".into(),
            kid: kid.0.clone(),
        };

        Ok(Self {
            kid,
            encoding_key,
            jwk,
            signing_key,
        })
    }
}

/// RFC 7638 thumbprint for an EC P-256 public key.
///
/// Canonical JWK JSON: members in lexical order, no whitespace:
/// `{"crv":"P-256","kty":"EC","x":"<x>","y":"<y>"}`.
fn rfc7638_thumbprint(x: &str, y: &str) -> String {
    let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
    let digest = Sha256::digest(canonical.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// Loads ES256 PEM keys from a directory.
///
/// Filename convention:
/// - `*.active.pem` — the active signing key. Exactly one required.
/// - `*.pem` (any other) — rotation-window keys: served in the JWKS
///   so consumers caching the JWKS still verify recently-rotated
///   tokens, but not used for new signatures.
pub struct FileKeyStore {
    active: LoadedKey,
    rotation_window: Vec<LoadedKey>,
}

impl std::fmt::Debug for FileKeyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileKeyStore")
            .field("active_kid", &self.active.kid)
            .field("rotation_window_kids", &self.rotation_window.iter().map(|k| &k.kid).collect::<Vec<_>>())
            .finish()
    }
}

impl FileKeyStore {
    /// Load all `*.pem` files from `dir`.
    ///
    /// # Errors
    /// - `CoreError::InvalidKey` if no `*.active.pem` is found, or more
    ///   than one, or any PEM fails to parse.
    /// - `CoreError::Io` on directory-read failures.
    // `.pem` / `.active.pem` are a deliberate lowercase filename
    // convention; case-insensitivity isn't a requirement here, and
    // `.active.pem` is not a single extension that `Path::extension`
    // could match anyway.
    #[allow(clippy::case_sensitive_file_extension_comparisons)]
    pub fn load(dir: impl AsRef<Path>) -> Result<Self, CoreError> {
        let dir = dir.as_ref();
        let mut active: Option<LoadedKey> = None;
        let mut rotation_window = Vec::new();

        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n.to_string(),
                None => continue,
            };
            if !name.ends_with(".pem") {
                continue;
            }
            let pem = std::fs::read_to_string(&path)?;
            let key = LoadedKey::from_pem(&pem).map_err(|e| {
                CoreError::InvalidKey(format!("{}: {e}", path.display()))
            })?;
            if name.ends_with(".active.pem") {
                if active.is_some() {
                    return Err(CoreError::InvalidKey(
                        "more than one *.active.pem in key directory".into(),
                    ));
                }
                active = Some(key);
            } else {
                rotation_window.push(key);
            }
        }

        let active = active.ok_or_else(|| {
            CoreError::InvalidKey(format!(
                "no *.active.pem in {} — exactly one required",
                dir.display()
            ))
        })?;

        Ok(Self {
            active,
            rotation_window,
        })
    }
}

#[async_trait]
impl KeyStore for FileKeyStore {
    async fn active_kid(&self) -> Result<Kid, CoreError> {
        Ok(self.active.kid.clone())
    }

    async fn active_encoding_key(&self) -> Result<(Kid, EncodingKey), CoreError> {
        Ok((self.active.kid.clone(), self.active.encoding_key.clone()))
    }

    async fn jwks(&self) -> Result<Jwks, CoreError> {
        let mut keys = Vec::with_capacity(1 + self.rotation_window.len());
        keys.push(self.active.jwk.clone());
        for k in &self.rotation_window {
            keys.push(k.jwk.clone());
        }
        Ok(Jwks { keys })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::pkcs8::{EncodePrivateKey, LineEnding};
    use p256::SecretKey;

    /// Generate a fresh P-256 key and return its PKCS#8 PEM.
    fn fresh_pem() -> String {
        let sk = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        sk.to_pkcs8_pem(LineEnding::LF).unwrap().to_string()
    }

    #[test]
    fn loaded_key_parses_pkcs8_pem() {
        let lk = LoadedKey::from_pem(&fresh_pem()).unwrap();
        assert_eq!(lk.jwk.kty, "EC");
        assert_eq!(lk.jwk.crv, "P-256");
        assert_eq!(lk.jwk.alg, "ES256");
        assert_eq!(lk.jwk.use_, "sig");
        assert!(!lk.jwk.x.is_empty());
        assert!(!lk.jwk.y.is_empty());
        assert_eq!(lk.kid.0, lk.jwk.kid);
    }

    #[test]
    fn thumbprint_is_deterministic() {
        let pem = fresh_pem();
        let a = LoadedKey::from_pem(&pem).unwrap();
        let b = LoadedKey::from_pem(&pem).unwrap();
        assert_eq!(a.kid, b.kid);
    }

    #[test]
    fn distinct_keys_have_distinct_kids() {
        let a = LoadedKey::from_pem(&fresh_pem()).unwrap();
        let b = LoadedKey::from_pem(&fresh_pem()).unwrap();
        assert_ne!(a.kid, b.kid);
    }

    #[test]
    fn rejects_garbage_pem() {
        let err = LoadedKey::from_pem("-----BEGIN PRIVATE KEY-----\nnotbase64\n-----END PRIVATE KEY-----\n")
            .unwrap_err();
        assert!(matches!(err, CoreError::InvalidKey(_)));
    }

    #[tokio::test]
    async fn file_key_store_loads_active_key() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("k1.active.pem"), fresh_pem()).unwrap();
        let store = FileKeyStore::load(dir.path()).unwrap();
        let kid = store.active_kid().await.unwrap();
        assert!(!kid.0.is_empty());
        let jwks = store.jwks().await.unwrap();
        assert_eq!(jwks.keys.len(), 1);
        assert_eq!(jwks.keys[0].kid, kid.0);
    }

    #[tokio::test]
    async fn file_key_store_includes_rotation_window_in_jwks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("new.active.pem"), fresh_pem()).unwrap();
        std::fs::write(dir.path().join("old.pem"), fresh_pem()).unwrap();
        let store = FileKeyStore::load(dir.path()).unwrap();
        let jwks = store.jwks().await.unwrap();
        assert_eq!(jwks.keys.len(), 2);
        // Active key is first.
        assert_eq!(jwks.keys[0].kid, store.active_kid().await.unwrap().0);
    }

    #[test]
    fn file_key_store_rejects_no_active_key() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("old.pem"), fresh_pem()).unwrap();
        let err = FileKeyStore::load(dir.path()).unwrap_err();
        assert!(matches!(err, CoreError::InvalidKey(_)));
    }

    #[test]
    fn file_key_store_rejects_two_active_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.active.pem"), fresh_pem()).unwrap();
        std::fs::write(dir.path().join("b.active.pem"), fresh_pem()).unwrap();
        let err = FileKeyStore::load(dir.path()).unwrap_err();
        assert!(matches!(err, CoreError::InvalidKey(_)));
    }

    #[test]
    fn file_key_store_ignores_non_pem_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("k1.active.pem"), fresh_pem()).unwrap();
        std::fs::write(dir.path().join("README.txt"), "not a key").unwrap();
        std::fs::write(dir.path().join("notes.md"), "# notes").unwrap();
        let store = FileKeyStore::load(dir.path()).unwrap();
        assert_eq!(store.jwks_len_for_test(), 1);
    }

    impl FileKeyStore {
        fn jwks_len_for_test(&self) -> usize {
            1 + self.rotation_window.len()
        }
    }

    #[tokio::test]
    async fn jwks_serializes_with_expected_fields() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("k1.active.pem"), fresh_pem()).unwrap();
        let store = FileKeyStore::load(dir.path()).unwrap();
        let jwks = store.jwks().await.unwrap();
        let json = serde_json::to_value(&jwks).unwrap();
        let k0 = &json["keys"][0];
        assert_eq!(k0["kty"], "EC");
        assert_eq!(k0["crv"], "P-256");
        assert_eq!(k0["use"], "sig");
        assert_eq!(k0["alg"], "ES256");
        assert!(k0["x"].is_string());
        assert!(k0["y"].is_string());
        assert!(k0["kid"].is_string());
    }
}

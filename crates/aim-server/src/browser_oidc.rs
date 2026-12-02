//! Verification of a configured browser ID token for `POST /verify`.

use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::collections::{hash_map::Entry, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    issuer: String,
    audience: String,
    jwks: Jwks,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<RsaKey>,
}

#[derive(Deserialize)]
struct RsaKey {
    kid: String,
    kty: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    key_ops: Option<Vec<String>>,
    n: String,
    e: String,
}

#[derive(Deserialize)]
struct OidcClaims {
    sub: String,
    iat: u64,
    exp: u64,
    aud: Audience,
    azp: Option<String>,
    act: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    Single(String),
    Multiple(Vec<String>),
}

impl Audience {
    fn authorized_for(&self, client: &str, azp: Option<&str>) -> bool {
        if azp.is_some_and(|authorized| authorized != client) {
            return false;
        }
        match self {
            Self::Single(id) => id == client,
            Self::Multiple(ids) if ids.len() == 1 => ids[0] == client,
            // Extra audiences must be understood and trusted by this RP. This profile
            // trusts only the configured Webfold client.
            Self::Multiple(_) => false,
        }
    }
}

/// Trust for one OIDC issuer, client ID, and set of RS256 signing keys.
/// The profile is used only on the verification route and grants no scopes.
pub struct BrowserOidc {
    audience: String,
    validation: Validation,
    keys: HashMap<String, DecodingKey>,
}

impl BrowserOidc {
    /// Read the issuer, audience and public JWKS from an operator-owned JSON file.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let config: Config = serde_json::from_slice(bytes)
            .map_err(|error| format!("invalid browser OIDC trust configuration: {error}"))?;
        if !config.issuer.starts_with("https://") || config.audience.trim().is_empty() {
            return Err("browser OIDC trust requires an HTTPS issuer and a client ID".into());
        }
        let mut keys = HashMap::new();
        for key in config.jwks.keys {
            if key.kty != "RSA"
                || key.alg.as_deref().is_some_and(|alg| alg != "RS256")
                || key.usage.as_deref().is_some_and(|usage| usage != "sig")
                || key
                    .key_ops
                    .is_some_and(|ops| !ops.iter().any(|op| op == "verify"))
                || key.kid.is_empty()
            {
                continue;
            }
            let Entry::Vacant(slot) = keys.entry(key.kid) else {
                return Err("duplicate browser OIDC signing key ID".into());
            };
            let decoder = DecodingKey::from_rsa_components(&key.n, &key.e)
                .map_err(|error| format!("invalid browser OIDC signing key: {error}"))?;
            slot.insert(decoder);
        }
        if keys.is_empty() {
            return Err("browser OIDC trust has no RS256 signing keys".into());
        }
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[config.issuer]);
        validation.set_audience(&[&config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.validate_nbf = true;
        validation.leeway = 0;
        Ok(Self {
            audience: config.audience,
            validation,
            keys,
        })
    }

    /// Distinguish the configured OIDC profile from AIM's existing ES256 path.
    pub(crate) fn applies(token: &str) -> bool {
        decode_header(token).is_ok_and(|header| header.alg == Algorithm::RS256)
    }

    pub(crate) fn verify(&self, token: &str, audience: &str) -> Option<(String, u64)> {
        if audience != self.audience {
            return None;
        }
        let header = decode_header(token).ok()?;
        if header.alg != Algorithm::RS256 {
            return None;
        }
        let key = self.keys.get(header.kid.as_ref()?)?;
        let claims = decode::<OidcClaims>(token, key, &self.validation)
            .ok()?
            .claims;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        if claims.sub.trim().is_empty()
            || claims.iat > now
            || claims.exp <= now
            || claims.exp <= claims.iat
            || claims.act.is_some()
            || !claims.aud.authorized_for(audience, claims.azp.as_deref())
        {
            return None;
        }
        Some((claims.sub, claims.iat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use jsonwebtoken::{encode, EncodingKey, Header};
    use rsa::{pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts, Generate, PrivateKey};
    use serde_json::{json, Value};

    #[test]
    fn browser_id_tokens_bind_the_rsa_key_issuer_and_exact_client() {
        const ISSUER: &str = "https://identity.example.test";
        const AUDIENCE: &str = "webfold-test";
        const SUBJECT: &str = "oidc-test";
        const KID: &str = "test";

        let private_key = PrivateKey::generate();
        let public_key = private_key.to_public_key();
        let modulus: &rsa::BoxedUint = public_key.n().as_ref();
        let der = private_key.to_pkcs1_der().unwrap();
        let signing_key = EncodingKey::from_rsa_der(der.as_bytes());
        let trust = json!({
            "issuer": ISSUER,
            "audience": AUDIENCE,
            "jwks": { "keys": [{
                "kty": "RSA",
                "alg": "RS256",
                "use": "sig",
                "kid": KID,
                "n": URL_SAFE_NO_PAD.encode(modulus.to_be_bytes_trimmed_vartime()),
                "e": URL_SAFE_NO_PAD.encode(public_key.e().to_be_bytes_trimmed_vartime())
            }] }
        });
        let verifier = BrowserOidc::from_json(&serde_json::to_vec(&trust).unwrap()).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let claims = json!({
            "iss": ISSUER,
            "aud": AUDIENCE,
            "sub": SUBJECT,
            "iat": now - 60,
            "exp": now + 300,
        });
        let sign = |claims: &Value, kid: &str| {
            let mut header = Header::new(Algorithm::RS256);
            header.kid = Some(kid.to_owned());
            encode(&header, claims, &signing_key).unwrap()
        };

        for audience in [json!(AUDIENCE), json!([AUDIENCE])] {
            let mut claims = claims.clone();
            claims["aud"] = audience;
            let token = sign(&claims, KID);
            assert_eq!(verifier.verify(&token, AUDIENCE).unwrap().0, SUBJECT);
            assert!(verifier.verify(&token, "different-test").is_none());
        }

        for (case, field, value, kid) in [
            ("expired", "exp", json!(now - 1), KID),
            ("wrong_client", "aud", json!("different-test"), KID),
            (
                "wrong_issuer",
                "iss",
                json!("https://elsewhere.example.test"),
                KID,
            ),
            ("unknown_key", "aud", json!(AUDIENCE), "unknown"),
            (
                "multi_audience",
                "aud",
                json!([AUDIENCE, "different-test"]),
                KID,
            ),
            ("delegated", "act", json!({"sub": "other-test"}), KID),
        ] {
            let mut claims = claims.clone();
            claims[field] = value;
            if case == "multi_audience" {
                claims["azp"] = json!(AUDIENCE);
            }
            let token = sign(&claims, kid);
            assert!(verifier.verify(&token, AUDIENCE).is_none(), "{case}");
        }
    }
}

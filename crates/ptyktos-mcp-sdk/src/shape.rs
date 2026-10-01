//! Argument shape extraction.
//!
//! Two helpers the SDK uses to populate `ptyktos.agent_usage.v1`
//! fields without ever recording raw argument values:
//!
//! - [`argument_keys`] — pulls the top-level JSON-object keys from
//!   an args object. Never the values.
//! - [`canonical_bytes`] — canonical-JSON byte form (no whitespace,
//!   sorted keys) suitable for hashing. Use this with
//!   `aim_core::shape_hash_from_bytes` for `request_shape_hash`.
//! - [`shape_hash`] — convenience wrapper around the above.

use serde_json::Value;

/// Extract the top-level keys of a JSON object. For non-object
/// inputs (arrays, scalars, missing) returns an empty `Vec`.
///
/// This is the source of the `ptyktos.agent_usage.v1`
/// `argument_keys` field — never the values themselves.
#[must_use]
pub fn argument_keys(args: &Value) -> Vec<String> {
    match args {
        Value::Object(map) => {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            keys
        }
        _ => Vec::new(),
    }
}

/// Canonical-JSON byte form: serde_json's default (no whitespace,
/// fields in source order). The SDK does NOT sort keys — callers
/// that need sorted-key canonicalisation (for deterministic
/// `request_shape_hash`) should sort upstream.
#[must_use]
pub fn canonical_bytes(args: &Value) -> Vec<u8> {
    serde_json::to_vec(args).unwrap_or_default()
}

/// `sha256:<base64url>` of the canonical bytes. Convenience
/// wrapper — `aim_core::shape_hash_from_value` does the same
/// thing.
#[must_use]
pub fn shape_hash(args: &Value) -> String {
    aim_core::shape_hash_from_value(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_pulled_in_sorted_order() {
        let v = json!({"b": 1, "a": 2, "c": 3});
        assert_eq!(argument_keys(&v), vec!["a", "b", "c"]);
    }

    #[test]
    fn non_object_returns_empty() {
        assert!(argument_keys(&json!([1, 2, 3])).is_empty());
        assert!(argument_keys(&json!("scalar")).is_empty());
        assert!(argument_keys(&json!(null)).is_empty());
    }

    #[test]
    fn canonical_bytes_round_trips() {
        let v = json!({"b": 1, "a": 2});
        let bytes = canonical_bytes(&v);
        let parsed: Value = serde_json::from_slice(&bytes).expect("parse");
        assert_eq!(parsed, v);
    }

    #[test]
    fn shape_hash_is_stable_for_same_input() {
        let v = json!({"a": 1, "b": 2});
        let h1 = shape_hash(&v);
        let h2 = shape_hash(&v);
        assert_eq!(h1, h2);
        assert!(h1.starts_with("sha256:"));
    }

    #[test]
    fn shape_hash_changes_with_value() {
        let a = shape_hash(&json!({"a": 1}));
        let b = shape_hash(&json!({"a": 2}));
        assert_ne!(a, b);
    }
}

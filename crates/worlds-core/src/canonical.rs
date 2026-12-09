//! Canonical JSON (RFC 8785, JCS) and BLAKE3 content hashes.

use serde::Serialize;

use crate::error::{ErrorCode, WorldsError};

/// Prefix of every content hash Worlds writes.
pub const HASH_PREFIX: &str = "blake3:";

/// RFC 8785 serialization of `value` as a UTF-8 string.
pub fn canonical_json<T: Serialize>(value: &T) -> Result<String, WorldsError> {
    serde_json_canonicalizer::to_string(value).map_err(|e| {
        WorldsError::new(
            ErrorCode::W0001,
            format!("value cannot be canonicalized: {e}"),
        )
    })
}

/// `blake3:<hex>` of raw bytes.
pub fn content_hash(bytes: &[u8]) -> String {
    format!("{HASH_PREFIX}{}", blake3::hash(bytes).to_hex())
}

/// `blake3:<hex>` of the canonical JSON of `value`.
pub fn canonical_hash<T: Serialize>(value: &T) -> Result<String, WorldsError> {
    Ok(content_hash(canonical_json(value)?.as_bytes()))
}

/// One canonical JSONL line: canonical JSON followed by a single LF.
pub fn jsonl_line<T: Serialize>(value: &T) -> Result<String, WorldsError> {
    let mut line = canonical_json(value)?;
    line.push('\n');
    Ok(line)
}

/// Whether `s` looks like a hash this module produces.
pub fn is_content_hash(s: &str) -> bool {
    s.strip_prefix(HASH_PREFIX)
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_json_ignores_source_field_order() {
        let a: serde_json::Value = serde_json::from_str(r#"{"b":1,"a":{"y":2,"x":1}}"#).unwrap();
        let b: serde_json::Value = serde_json::from_str(r#"{"a":{"x":1,"y":2},"b":1}"#).unwrap();
        assert_eq!(canonical_json(&a).unwrap(), canonical_json(&b).unwrap());
        assert_eq!(canonical_json(&a).unwrap(), r#"{"a":{"x":1,"y":2},"b":1}"#);
    }

    #[test]
    fn canonical_json_serializes_numbers_like_ecmascript() {
        let v = json!([1.0, 0.5, 1e21, 2863.123456789, -0.0]);
        assert_eq!(
            canonical_json(&v).unwrap(),
            "[1,0.5,1e+21,2863.123456789,0]"
        );
    }

    #[test]
    fn content_hash_has_prefix_and_is_stable() {
        let h = content_hash(b"abc");
        assert!(is_content_hash(&h));
        assert_eq!(h, content_hash(b"abc"));
        assert_ne!(h, content_hash(b"abd"));
    }

    #[test]
    fn jsonl_line_ends_with_single_lf() {
        let line = jsonl_line(&json!({"a": 1})).unwrap();
        assert_eq!(line, "{\"a\":1}\n");
    }
}

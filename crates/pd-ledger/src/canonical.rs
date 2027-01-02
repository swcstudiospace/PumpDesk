//! Canonical JSON: the byte form the ledger hash chain is computed over.
//!
//! Port of `core/idempotency.py::canonical_json`: sorted keys, separators
//! `(",", ":")`, floats forbidden (money is int, ratios are Decimal and are
//! carried as strings). No coercion of unknown leaf types.

use serde_json::Value;
use std::fmt::Write as _;

#[derive(Debug, thiserror::Error)]
pub enum CanonicalError {
    #[error("{0}: float leaves are forbidden (money is int, ratios are Decimal)")]
    FloatLeaf(String),
    #[error("{0}: non-string object key")]
    NonStringKey(String),
}

/// Serialise `value` to canonical JSON, rejecting float leaves.
pub fn canonical_json(value: &Value) -> Result<String, CanonicalError> {
    let mut out = String::new();
    write_value(value, "$", &mut out)?;
    Ok(out)
}

fn write_value(value: &Value, path: &str, out: &mut String) -> Result<(), CanonicalError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if n.is_f64() {
                return Err(CanonicalError::FloatLeaf(path.to_string()));
            }
            // Integers (and u64) serialise exactly, as Python's json does.
            let _ = write!(out, "{n}");
        }
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).expect("string serialisation is infallible"));
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, &format!("{path}[{i}]"), out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            // serde_json's default Map preserves insertion order; canonical
            // form requires sorted keys, so sort explicitly (BTreeMap-backed
            // maps are already sorted; this is correct either way).
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(
                    &serde_json::to_string(k).expect("string serialisation is infallible"),
                );
                out.push(':');
                write_value(v, &format!("{path}.{k}"), out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sorted_keys_and_separators() {
        let v = json!({"b": 1, "a": {"d": [1, 2], "c": "x"}});
        assert_eq!(
            canonical_json(&v).unwrap(),
            r#"{"a":{"c":"x","d":[1,2]},"b":1}"#
        );
    }

    #[test]
    fn floats_rejected() {
        let v = json!({"x": 1.5});
        assert!(canonical_json(&v).is_err());
    }

    #[test]
    fn decimal_as_string_passes() {
        let v = json!({"price": "0.0001"});
        assert_eq!(canonical_json(&v).unwrap(), r#"{"price":"0.0001"}"#);
    }
}

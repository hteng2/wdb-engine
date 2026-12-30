//! Original wire-state template used to preserve unknown keys, key order, and
//! untouched values across ticks.

use serde_json::{Map, Value};

/// Immutable original state object from which per-tick outputs are built.
///
/// The reference state preserves unknown top-level keys and nested payloads
/// (`mm`, `physics` definitions, etc.) verbatim. V2 keeps that template so a
/// canonical `to_value()` output can be reconstructed without re-inventing
/// default keys.
#[derive(Clone, Debug)]
pub struct WireTemplate {
    original: Value,
}

impl WireTemplate {
    pub fn new(original: Value) -> Self {
        Self { original }
    }

    pub fn as_value(&self) -> &Value {
        &self.original
    }

    pub fn into_value(self) -> Value {
        self.original
    }

    pub fn clone_value(&self) -> Value {
        self.original.clone()
    }

    /// Clone the template and let `overlay` replace known top-level fields.
    /// Existing keys keep their original position; missing keys are appended by
    /// `overlay` in whatever order it chooses.
    pub fn overlay_top_level(&self, overlay: impl FnOnce(&mut Map<String, Value>)) -> Value {
        let mut value = self.original.clone();
        if let Value::Object(object) = &mut value {
            overlay(object);
        }
        value
    }

    pub fn top_level_keys(&self) -> Vec<&str> {
        self.original
            .as_object()
            .map(|object| object.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::v2::wire::value::set_key_preserving_order;
    use serde_json::json;

    #[test]
    fn overlay_preserves_unknown_keys_and_order() {
        let template = WireTemplate::new(json!({
            "seed": 0,
            "unknown": {"kept": [1, 2, 3]},
            "rl": 0
        }));
        let out = template.overlay_top_level(|object| {
            set_key_preserving_order(object, "rl", json!(1));
            object.insert("added".to_string(), json!(true));
        });
        let keys: Vec<_> = out
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, vec!["seed", "unknown", "rl", "added"]);
        assert_eq!(out["unknown"], json!({"kept": [1, 2, 3]}));
        assert_eq!(out["rl"], json!(1));
    }
}

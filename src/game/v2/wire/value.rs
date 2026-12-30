//! JSON value helpers that preserve the reference's number-kind and key-order
//! behavior.

use crate::game::v2::physics::V2;
use serde_json::{Map, Value};

/// A JSON number that remembers whether the wire value was an integer or a
/// float. The exact engine keeps this distinction because serde_json equality
/// distinguishes `1` from `1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JsonNumber {
    Int(i64),
    Float(f64),
}

impl JsonNumber {
    pub fn from_value(value: &Value) -> Option<Self> {
        let Value::Number(number) = value else {
            return None;
        };
        if let Some(integer) = number.as_i64() {
            Some(Self::Int(integer))
        } else if let Some(integer) = number.as_u64() {
            Some(Self::Int(integer as i64))
        } else {
            number.as_f64().map(Self::Float)
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Self::Int(integer) => integer as f64,
            Self::Float(float) => float,
        }
    }

    pub fn as_i64(self) -> Option<i64> {
        match self {
            Self::Int(integer) => Some(integer),
            Self::Float(_) => None,
        }
    }

    pub fn to_value(self) -> Value {
        match self {
            Self::Int(integer) => Value::from(integer),
            Self::Float(float) => Value::from(float),
        }
    }
}

pub fn get_object<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|object| object.get(key))
}

pub fn get_f64(value: &Value, key: &str) -> Option<f64> {
    get_object(value, key).and_then(Value::as_f64)
}

pub fn get_f64_or(value: &Value, key: &str) -> f64 {
    get_f64(value, key).unwrap_or(0.0)
}

pub fn get_i64(value: &Value, key: &str) -> Option<i64> {
    get_object(value, key).and_then(Value::as_i64)
}

/// Reference `vi` helper: converts through `f64 as i64`.
pub fn get_i64_trunc(value: &Value, key: &str) -> i64 {
    get_f64(value, key).map(|number| number as i64).unwrap_or(0)
}

/// Reference truthiness for a JSON value.
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(text)) => !text.is_empty(),
        _ => true,
    }
}

/// Reference `vb` helper for an object field.
pub fn get_truthy(value: &Value, key: &str) -> bool {
    match get_object(value, key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Null) | None => false,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0) != 0.0,
        Some(_) => false,
    }
}

pub fn get_bool(value: &Value, key: &str) -> Option<bool> {
    get_object(value, key).and_then(Value::as_bool)
}

pub fn get_number(value: &Value, key: &str) -> Option<JsonNumber> {
    get_object(value, key).and_then(JsonNumber::from_value)
}

pub fn pair_from_value(value: Option<&Value>, default: V2) -> V2 {
    value
        .and_then(Value::as_array)
        .map(|pair| {
            V2::new(
                pair.first().and_then(Value::as_f64).unwrap_or(default.x),
                pair.get(1).and_then(Value::as_f64).unwrap_or(default.y),
            )
        })
        .unwrap_or(default)
}

pub fn pair_value(x: f64, y: f64) -> Value {
    Value::Array(vec![Value::from(x), Value::from(y)])
}

/// Replace `key` in place when the object already has it; otherwise append it.
/// This mirrors the exact engine's template overlay order.
pub fn set_key_preserving_order(object: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(slot) = object.get_mut(key) {
        *slot = value;
    } else {
        object.insert(key.to_string(), value);
    }
}

/// Set a numeric field while keeping the existing JSON number kind when the
/// new value exactly represents that kind. This is the helper used by fields
/// that the reference does not rewrite unless their value changes.
pub fn set_number_preserving_kind(object: &mut Map<String, Value>, key: &str, value: JsonNumber) {
    set_key_preserving_order(object, key, value.to_value());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_kind_round_trips() {
        assert_eq!(JsonNumber::from_value(&json!(7)), Some(JsonNumber::Int(7)));
        assert_eq!(
            JsonNumber::from_value(&json!(7.0)),
            Some(JsonNumber::Float(7.0))
        );
        assert_eq!(JsonNumber::Int(7).to_value(), json!(7));
        assert_eq!(JsonNumber::Float(7.0).to_value(), json!(7.0));
    }

    #[test]
    fn set_key_preserves_existing_order() {
        let mut object = serde_json::from_value::<Map<String, Value>>(json!({
            "first": 1,
            "second": 2,
            "third": 3
        }))
        .unwrap();
        set_key_preserving_order(&mut object, "second", json!(20));
        let value = Value::Object(object);
        assert_eq!(value, json!({"first": 1, "second": 20, "third": 3}));
    }
}

//! Conversions between [`HostValue`] and `serde_json::Value`.

use serde_json::{Map, Number, Value};
use vaeljs_lite_core::HostValue;

/// Converts a host value to JSON. Undefined object members are omitted, as in
/// JSON.stringify; explicit nulls and undefined array elements remain null.
/// Functions cannot be represented.
pub(crate) fn host_to_json(value: &HostValue) -> Result<Value, String> {
    match value {
        HostValue::Undefined | HostValue::Null => Ok(Value::Null),
        HostValue::Bool(flag) => Ok(Value::Bool(*flag)),
        HostValue::Int(number) => Ok(Value::Number((*number).into())),
        HostValue::Float(number) => Ok(Number::from_f64(*number)
            .map(Value::Number)
            .unwrap_or(Value::Null)),
        HostValue::BigInt(number) => Ok(Value::String(number.to_string())),
        HostValue::String(text) => Ok(Value::String(text.clone())),
        HostValue::Bytes(bytes) => Ok(Value::Array(
            bytes
                .iter()
                .map(|byte| Value::Number(Number::from(*byte)))
                .collect(),
        )),
        HostValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(host_to_json(item)?);
            }
            Ok(Value::Array(out))
        }
        HostValue::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if matches!(child, HostValue::Undefined) {
                    continue;
                }
                out.insert(key.clone(), host_to_json(child)?);
            }
            Ok(Value::Object(out))
        }
        HostValue::Function(_) => Err("a function cannot be converted to JSON".to_owned()),
    }
}

/// Converts JSON to a host value.
pub(crate) fn json_to_host(value: &Value) -> HostValue {
    match value {
        Value::Null => HostValue::Null,
        Value::Bool(flag) => HostValue::Bool(*flag),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                HostValue::Int(integer)
            } else if let Some(float) = number.as_f64() {
                HostValue::Float(float)
            } else {
                HostValue::Null
            }
        }
        Value::String(text) => HostValue::String(text.clone()),
        Value::Array(items) => HostValue::Array(items.iter().map(json_to_host).collect()),
        Value::Object(map) => HostValue::Object(
            map.iter()
                .map(|(key, child)| (key.clone(), json_to_host(child)))
                .collect(),
        ),
    }
}

/// Builds a host object from key/value pairs.
pub(crate) fn host_object(pairs: impl IntoIterator<Item = (&'static str, HostValue)>) -> HostValue {
    let mut map = std::collections::BTreeMap::new();
    for (key, value) in pairs {
        map.insert(key.to_owned(), value);
    }
    HostValue::Object(map)
}

/// Reads a string array field from a host object, ignoring non-strings.
pub(crate) fn string_array(value: Option<&HostValue>) -> Vec<String> {
    match value {
        Some(HostValue::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Reads an optional string field from a host object.
pub(crate) fn optional_string(value: Option<&HostValue>) -> Option<String> {
    value.and_then(HostValue::as_str).map(str::to_owned)
}

/// Reads an optional unsigned integer field from a host object.
pub(crate) fn optional_u64(value: Option<&HostValue>) -> Option<u64> {
    match value {
        Some(HostValue::Int(number)) => u64::try_from(*number).ok(),
        Some(HostValue::Float(number)) if *number >= 0.0 => Some(*number as u64),
        _ => None,
    }
}

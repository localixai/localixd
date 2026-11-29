//! Small total helpers over `serde_json::Value`: no indexing that can panic (P4), `null` read as
//! absent where ACP says so (v1 "null is omission"; v2 "omitting the key or supplying null means
//! unsupported" for markers, ACP v2 migration, "Support markers are objects, not booleans").

use localixd_contracts::acp::Error;
use serde_json::{Map, Value, json};

/// A JSON object.
pub(crate) type Object = Map<String, Value>;

/// `value` as an object, or an empty one when it is not.
pub(crate) fn object(value: Value) -> Object {
    match value {
        Value::Object(map) => map,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            Object::new()
        }
    }
}

/// The value at `key`, when it is there and not `null`.
pub(crate) fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|found| !found.is_null())
}

/// The string at `key`.
pub(crate) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Whether a support marker is present at `path` (an object, or `true` for v1's booleans).
pub(crate) fn marker(value: &Value, path: &[&str]) -> bool {
    let mut at = value;
    for key in path {
        match get(at, key) {
            Some(next) => at = next,
            None => return false,
        }
    }
    at.is_object() || at.as_bool() == Some(true)
}

/// Removes every key whose value is `null` (v1 reads `null` as omission, "Tool calls").
pub(crate) fn drop_nulls(map: &mut Object) {
    map.retain(|_, value| !value.is_null());
}

/// Moves the value at `from` to `to`, when there is one.
pub(crate) fn rename(map: &mut Object, from: &str, to: &str) {
    if let Some(value) = map.remove(from) {
        map.insert(to.to_owned(), value);
    }
}

/// Copies `key` from `from` into `to` when it is there and not `null`.
pub(crate) fn carry(from: &Value, to: &mut Object, key: &str) {
    if let Some(value) = get(from, key) {
        to.insert(key.to_owned(), value.clone());
    }
}

/// An empty support marker, `{}`.
pub(crate) fn mark() -> Value {
    json!({})
}

/// `-32601`: the peer does not have the method, or did not advertise it (ACP v2 migration,
/// "Errors").
pub(crate) fn method_not_found() -> Error {
    Error::method_not_found()
}

/// `-32602`: params the other version cannot say (ACP v2 migration, "Errors"); `why` names the
/// field, never a value (S7).
pub(crate) fn invalid_params(why: &'static str) -> Error {
    Error::invalid_params().data(Value::from(why))
}

/// The stop reasons v1 has (`v1.schema.json` `$defs/StopReason`).
pub(crate) const V1_STOP_REASONS: [&str; 5] = [
    "end_turn",
    "max_tokens",
    "max_turn_requests",
    "refusal",
    "cancelled",
];

//! The official ACP v2 schema, both ways the daemon meets it: as the Rust schema crate's own types
//! describe themselves (schemars, the derive the spec's file is generated from), and as the
//! TypeScript SDK the web reads ships it (`schema/v2/schema.unstable.json`, recorded in
//! `schema/acp-sdk/`). Both with every unstable piece, as the daemon takes the unstable
//! draft.

#![allow(dead_code, reason = "shared by two tests; each uses a part")]

use agent_client_protocol_schema::v2 as acp;
use schemars::JsonSchema;
use serde_json::{Map, Value};

/// The TypeScript SDK's schema as recorded, with its licence and the version it came from.
fn ts_sdk() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/acp-sdk")
}

/// The version of the TypeScript SDK the schema was recorded from (`VERSION`).
pub(crate) fn ts_version() -> String {
    let path = ts_sdk().join("VERSION");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    text.trim().to_owned()
}

/// The TypeScript SDK's v2 schema, its definitions by name.
pub(crate) fn ts_defs() -> Map<String, Value> {
    let path = ts_sdk().join("schema.unstable.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let schema: Value = serde_json::from_str(&text).unwrap();
    schema["$defs"].as_object().unwrap().clone()
}

/// The schema crate's own definitions, reached from every message either side sends.
fn reach<T: JsonSchema>(generator: &mut schemars::SchemaGenerator) {
    let _schema = generator.subschema_for::<T>();
}

pub(crate) fn rust_defs() -> Map<String, Value> {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    reach::<acp::AgentRequest>(&mut generator);
    reach::<acp::AgentResponse>(&mut generator);
    reach::<acp::AgentNotification>(&mut generator);
    reach::<acp::ClientRequest>(&mut generator);
    reach::<acp::ClientResponse>(&mut generator);
    reach::<acp::ClientNotification>(&mut generator);
    reach::<acp::ProtocolLevelNotification>(&mut generator);
    reach::<acp::ProxyRequest>(&mut generator);
    reach::<acp::ProxyResponse>(&mut generator);
    reach::<acp::ProxyNotification>(&mut generator);
    generator.take_definitions(true)
}

/// A definition as a shape: prose dropped (`description`, `title`, `examples`), a lone
/// `allOf: [{ $ref }]` read as the `$ref` it wraps (the TypeScript file's generator wraps every
/// described reference so; in 2020-12 they mean the same), and the schema `true` as `{}`.
pub(crate) fn shape(value: &Value) -> Value {
    match value {
        Value::Bool(true) => Value::Object(Map::new()),
        Value::Object(fields) => {
            let mut fields = fields.clone();
            let lone = fields
                .get("allOf")
                .and_then(Value::as_array)
                .filter(|all| all.len() == 1 && !fields.contains_key("$ref"))
                .and_then(|all| all[0].as_object())
                .filter(|only| only.len() == 1)
                .and_then(|only| only.get("$ref").cloned());
            if let Some(reference) = lone {
                fields.remove("allOf");
                fields.insert("$ref".into(), reference);
            }
            let kept = fields
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "description" | "title" | "examples"));
            let mut out: Map<String, Value> = kept
                .map(|(key, field)| (key.clone(), shape(field)))
                .collect();
            out.sort_keys();
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(shape).collect()),
        other @ (Value::Null | Value::Bool(false) | Value::Number(_) | Value::String(_)) => {
            other.clone()
        }
    }
}

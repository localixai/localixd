//! The protocol tables (`contracts::protocol`) cover ACP v2 exactly: every method the schema crate
//! names has one row in each table of its side and no row names a method it does not; every enum
//! and tagged union of the schema is decided, a tagged one value by value; every capability path is
//! a row.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "acp/defs.rs"]
mod defs;

use std::collections::BTreeSet;

use agent_client_protocol_schema::v2 as acp;
use localixd_contracts::ext::methods::Method;
use localixd_contracts::protocol::{
    AGENT_ACCESS_V2, AGENT_CAPABILITIES_V2, AGENT_METHODS_V2, CLIENT_CAPABILITIES_V2,
    CLIENT_METHODS_V2, ENUMS_V2, EXTENSION_ACCESS, EXTENSION_METHODS_V2, EnumDecision,
    PROTOCOL_METHODS_V2,
};
use serde_json::{Map, Value};

fn keys<T>(table: &[(&str, T)]) -> BTreeSet<String> {
    let keys: BTreeSet<String> = table.iter().map(|(key, _)| (*key).to_owned()).collect();
    assert_eq!(keys.len(), table.len(), "a table names a key twice");
    keys
}

/// The method names of one of the schema crate's name tables.
fn names(table: impl serde::Serialize) -> BTreeSet<String> {
    let value = serde_json::to_value(table).unwrap();
    value
        .as_object()
        .unwrap()
        .values()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_method_of_each_side_has_one_row() {
    let agent = names(acp::AGENT_METHOD_NAMES);
    assert_eq!(
        keys(AGENT_METHODS_V2),
        agent,
        "what the daemon answers as an agent"
    );
    assert_eq!(keys(AGENT_ACCESS_V2), agent, "what each agent method needs");
    assert_eq!(keys(CLIENT_METHODS_V2), names(acp::CLIENT_METHOD_NAMES));
    assert_eq!(
        keys(PROTOCOL_METHODS_V2),
        names(acp::PROTOCOL_LEVEL_METHOD_NAMES)
    );
    let ours: BTreeSet<String> = Method::ALL.iter().map(|m| m.name().to_owned()).collect();
    assert_eq!(keys(EXTENSION_METHODS_V2), ours);
    assert_eq!(keys(EXTENSION_ACCESS), ours);
}

/// Every enum and tagged union of the schema, as `name → values` (`tag=value` for a tag).
fn enums(defs: &Map<String, Value>) -> Vec<(String, BTreeSet<String>)> {
    let mut found = Vec::new();
    for (name, def) in defs {
        let mut values: BTreeSet<String> =
            def["enum"].as_array().map_or_else(BTreeSet::new, |all| {
                all.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            });
        let alternatives = def["oneOf"]
            .as_array()
            .into_iter()
            .chain(def["anyOf"].as_array())
            .flatten();
        for alternative in alternatives {
            if let Some(value) = alternative.get("const") {
                values.insert(
                    value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned),
                );
            }
            for (key, property) in alternative["properties"].as_object().into_iter().flatten() {
                if let Some(value) = property.get("const").and_then(Value::as_str) {
                    values.insert(format!("{key}={value}"));
                }
            }
        }
        if !values.is_empty() {
            found.push((name.clone(), values));
        }
    }
    found
}

#[test]
fn every_enum_and_tagged_union_is_decided_and_each_tag_value_by_value() {
    let found = enums(&defs::rust_defs());
    let decided = keys(ENUMS_V2);
    let named: BTreeSet<String> = found.iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(decided, named, "the enums of the schema");
    for (name, values) in &found {
        let decision = ENUMS_V2.iter().find(|(key, _)| key == name).unwrap().1;
        let EnumDecision::Tagged(tag, table) = decision else {
            continue;
        };
        let by_value: BTreeSet<String> = table
            .iter()
            .map(|(value, _)| format!("{tag}={value}"))
            .collect();
        assert_eq!(&by_value, values, "{name}: every value of its tag");
    }
}

/// What a property points at, through `$ref` and `anyOf: [{ $ref }, { type: null }]`.
fn target(property: &Value) -> Option<String> {
    let direct = property["$ref"].as_str();
    let mut inside = ["anyOf", "oneOf", "allOf"]
        .iter()
        .flat_map(|key| property[*key].as_array().into_iter().flatten());
    direct
        .or_else(|| inside.find_map(|alternative| alternative["$ref"].as_str()))
        .map(|reference| reference.trim_start_matches("#/$defs/").to_owned())
}

fn named(def: &Value) -> Vec<(&String, &Value)> {
    def["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| *key != "_meta" && value.is_object())
        .collect()
}

/// The capability paths under a capabilities definition: a leaf is a flag or an object with
/// nothing but `_meta`.
fn paths(defs: &Map<String, Value>, def: &str, prefix: &str, out: &mut BTreeSet<String>) {
    for (key, property) in named(&defs[def]) {
        match target(property) {
            Some(inner) if !named(&defs[&inner]).is_empty() => {
                paths(defs, &inner, &format!("{prefix}{key}."), out);
            }
            _ => {
                out.insert(format!("{prefix}{key}"));
            }
        }
    }
}

#[test]
fn every_capability_path_is_a_row() {
    let defs = defs::rust_defs();
    let (mut agent, mut client) = (BTreeSet::new(), BTreeSet::new());
    paths(&defs, "AgentCapabilities", "", &mut agent);
    paths(&defs, "ClientCapabilities", "", &mut client);
    assert_eq!(keys(AGENT_CAPABILITIES_V2), agent);
    assert_eq!(keys(CLIENT_CAPABILITIES_V2), client);
}

//! The form of `tests/fixtures/ai.localix.schema.json`: the one ACP's own schema has
//! (`schema/acp-sdk/schema.unstable.json`), so one generator reads both through one convention.
//!
//! - **`x-methods`** is grouped by the side that handles a message, `agent` and `client`; an
//!   entry names its `request` and `result`, or its `notification`, by a `$defs` reference.
//! - **`x-side` and `x-method`** are on every shape an entry names, and only on those, and they
//!   say the entry's side and method: both ways, no shape is two methods' (a shared shape gets a
//!   `{ "$ref": ... }` def of its own per method).
//! - **`x-meta`** names, per place, the types whose own `_meta` carries the key there (`in`); a
//!   name is a type of this document's `$defs` or of ACP v2's, never of both, and has a `_meta`
//!   property. A name may be a union (`anyOf` or `oneOf`) and then stands for every variant of
//!   it: allowed only when each variant, followed through its `allOf` references, has one.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

use std::collections::BTreeSet;

use serde_json::Value;

fn read(path: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// What `x-methods` says of each shape: (shape, side, method).
fn named_by_entries(doc: &Value) -> BTreeSet<(String, String, String)> {
    let mut named = BTreeSet::new();
    for (side, entries) in doc["x-methods"].as_object().unwrap() {
        for (method, entry) in entries.as_object().unwrap() {
            let fields = ["request", "result", "notification"];
            let refs: Vec<&str> = fields
                .iter()
                .filter_map(|field| entry.get(*field))
                .map(|reference| reference.as_str().unwrap())
                .collect();
            let shape = entry.get("request").is_some() && entry.get("result").is_some();
            let note = entry.get("notification").is_some() && refs.len() == 1;
            assert!(
                shape || note,
                "{side} {method}: request and result, or a notification"
            );
            assert!(
                entry["description"].is_string(),
                "{side} {method}: described"
            );
            for reference in refs {
                let def = reference.strip_prefix("#/$defs/").unwrap();
                assert!(
                    doc["$defs"].get(def).is_some(),
                    "{side} {method}: no def {def}"
                );
                assert!(
                    named.insert((def.to_owned(), side.clone(), method.clone())),
                    "{def} is named twice"
                );
            }
        }
    }
    named
}

#[test]
fn x_methods_and_the_shapes_name_each_other_both_ways() {
    let doc = read("tests/fixtures/ai.localix.schema.json");
    let sides: Vec<&String> = doc["x-methods"].as_object().unwrap().keys().collect();
    assert_eq!(
        sides,
        ["agent", "client"],
        "grouped by the handling side, as ACP's is"
    );
    for old in ["x-client-methods", "x-notifications"] {
        assert!(
            doc.get(old).is_none(),
            "{old} is gone: x-methods.client holds it"
        );
    }
    let by_entries = named_by_entries(&doc);
    let by_shapes: BTreeSet<(String, String, String)> = doc["$defs"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, def)| def.get("x-side").is_some() || def.get("x-method").is_some())
        .map(|(name, def)| {
            let say = |key: &str| def[key].as_str().unwrap_or_else(|| panic!("{name}: {key}"));
            (
                name.clone(),
                say("x-side").to_owned(),
                say("x-method").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        by_shapes, by_entries,
        "x-side and x-method are exactly what x-methods names"
    );
}

/// Why `name` (a def of `defs`) cannot stand in an `x-meta` place's `in`, if it cannot: a type
/// has a `_meta` property; a union has one in every variant, each followed through its `allOf`
/// references (which are defs of the same document), however deep.
fn lacks_meta(defs: &Value, name: &str) -> Option<String> {
    let Some(def) = defs.get(name) else {
        return Some(format!("{name} is not a def"));
    };
    if def["properties"].get("_meta").is_some() {
        return None;
    }
    let variants = ["anyOf", "oneOf"]
        .iter()
        .find_map(|union| def.get(*union)?.as_array());
    let Some(variants) = variants else {
        return Some(format!("{name} has no `_meta`"));
    };
    for (n, variant) in variants.iter().enumerate() {
        let refs: Vec<&str> = variant["allOf"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["$ref"].as_str()?.strip_prefix("#/$defs/"))
            .collect();
        let own = variant["properties"].get("_meta").is_some();
        let reached = refs.iter().find_map(|r| lacks_meta(defs, r));
        if !own && (refs.is_empty() || reached.is_some()) {
            return Some(format!(
                "{name} is a union and its variant {n} has no `_meta`{}",
                reached.map_or_default(|why| format!(" ({why})"))
            ));
        }
    }
    None
}

#[test]
fn a_union_stands_for_its_variants_only_when_each_has_a_meta() {
    let defs = serde_json::json!({
        "Plain": { "properties": { "_meta": {} } },
        "Bare": { "properties": {} },
        "Whole": { "anyOf": [
            { "allOf": [{ "$ref": "#/$defs/Plain" }] },
            { "properties": { "_meta": {} } },
        ] },
        "Nested": { "anyOf": [{ "allOf": [{ "$ref": "#/$defs/Whole" }] }] },
        "Open": { "anyOf": [{ "allOf": [{ "$ref": "#/$defs/Plain" }] }, { "properties": {} }] },
        "Reach": { "oneOf": [{ "allOf": [{ "$ref": "#/$defs/Bare" }] }] },
        "Deep": { "anyOf": [{ "allOf": [{ "$ref": "#/$defs/Open" }] }] },
    });
    for ok in ["Plain", "Nested"] {
        assert_eq!(lacks_meta(&defs, ok), None, "{ok}");
    }
    for refused in ["Bare", "Open", "Reach", "Deep", "Missing"] {
        assert!(lacks_meta(&defs, refused).is_some(), "{refused}");
    }
}

#[test]
fn x_meta_names_types_that_have_a_meta() {
    let doc = read("tests/fixtures/ai.localix.schema.json");
    let acp = read("schema/acp-sdk/schema.unstable.json");
    let (ours, theirs) = (&doc["$defs"], &acp["$defs"]);
    let mut places = 0;
    for (key, entries) in doc["x-meta"].as_object().unwrap() {
        for place in entries.as_array().unwrap() {
            places += 1;
            let names = place["in"].as_array().unwrap();
            assert!(!names.is_empty(), "{key}: a place names the types it is on");
            let unique: BTreeSet<&str> = names.iter().map(|n| n.as_str().unwrap()).collect();
            assert_eq!(unique.len(), names.len(), "{key}: a type once per place");
            for name in unique {
                let defs = match [ours.get(name), theirs.get(name)] {
                    [Some(_), Some(_)] => panic!("{key}: {name} is in both documents"),
                    [Some(_), None] => ours,
                    [None, Some(_)] => theirs,
                    [None, None] => panic!("{key}: {name} is in neither document"),
                };
                if let Some(why) = lacks_meta(defs, name) {
                    panic!("{key}: {why}");
                }
            }
        }
    }
    assert!(places >= 15, "{places} places: the check is not vacuous");
}

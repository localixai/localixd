//! The Rust contract against its JSON Schema, `tests/fixtures/ai.localix.schema.json` (which the
//! web's contract follows too): the schema is the source, and this test fails on any drift between
//! the two, both ways.
//!
//! - **Names.** Every method both ways (`x-methods.agent`, `x-methods.client`), notification,
//!   `_meta` key and error code the schema names is visited by [`contract::visit`] with the same
//!   shape names, in the same order, and every shape of the schema is held to a Rust type.
//! - **Rust takes what the schema takes.** For each shape, seeded values the schema takes
//!   ([`sample::valid`]) parse, write back to a value the schema takes, keep every field they
//!   had, and parse again to the same value.
//! - **Rust refuses what the schema refuses.** Every value one change away ([`sample::mutants`])
//!   is taken by Rust exactly when the schema takes it, but where zod refines a string in a way
//!   JSON Schema cannot say ([`REFINED`]): there Rust, like zod, may refuse more.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "schema/check.rs"]
mod check;
#[path = "schema/mutants.rs"]
mod mutants;
#[path = "schema/sample.rs"]
mod sample;
#[path = "schema/strings.rs"]
mod strings;

use std::collections::BTreeSet;

use check::{Check, def_of, schema_doc};
use localixd_contracts::ext::contract;
use localixd_contracts::ext::methods::Method;
use localixd_contracts::meta::MetaKey;
use serde_json::{Value, json};

fn keys(map: &Value) -> Vec<String> {
    map.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn the_rust_contract_is_the_zod_contract_both_ways() {
    let mut check = Check {
        doc: schema_doc(),
        ..Check::default()
    };
    contract::visit(&mut check);
    let doc = &check.doc;
    let sorted = |mut names: Vec<String>| {
        names.sort();
        names
    };
    let (agent, client) = (&doc["x-methods"]["agent"], &doc["x-methods"]["client"]);
    assert_eq!(
        keys(&doc["x-methods"]),
        ["agent", "client"],
        "x-methods is grouped by the side that handles a message, as ACP's is"
    );
    assert_eq!(
        check.methods,
        keys(agent),
        "the methods, in the contract's order"
    );
    let all: Vec<String> = Method::ALL
        .iter()
        .map(|method| method.name().to_owned())
        .collect();
    assert_eq!(check.methods, all, "Method::ALL is every method visited");
    let entries_with = |field: &str| client_entries(client, field);
    assert_eq!(check.client_methods, entries_with("request"));
    assert_eq!(
        sorted(check.notifications.clone()),
        sorted(entries_with("notification"))
    );
    assert_eq!(
        keys(client).len(),
        check.client_methods.len() + check.notifications.len(),
        "a client entry is a request or a notification, nothing else"
    );
    let meta = meta_shapes(doc);
    assert_eq!(
        check.meta, meta,
        "every _meta key with its shapes, in order"
    );
    let errors = error_shapes(doc);
    assert_eq!(sorted_pairs(check.errors.clone()), sorted_pairs(errors));
    let defs: BTreeSet<String> = keys(&doc["$defs"]).into_iter().collect();
    assert_eq!(
        check.checked, defs,
        "every shape of the schema is held to a Rust type"
    );
    assert!(
        check.mutants > 50_000,
        "{} mutants: the check is not vacuous",
        check.mutants
    );
    assert!(
        check.failures.is_empty(),
        "{} drifts, the first:\n{}",
        check.failures.len(),
        check
            .failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// The entries of `x-methods.client` that have `field` (`request` or `notification`), in order.
fn client_entries(client: &Value, field: &str) -> Vec<String> {
    let entries = client.as_object().unwrap().iter();
    let with = entries.filter(|(_, entry)| entry.get(field).is_some());
    with.map(|(name, _)| name.clone()).collect()
}

/// Every `_meta` key with the shape of each of its places, in the schema's order.
fn meta_shapes(doc: &Value) -> Vec<(String, String)> {
    doc["x-meta"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(key, entries)| {
            entries
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| (key.clone(), def_of(&entry["schema"])))
        })
        .collect()
}

/// Every error code with the shape of its `data`.
fn error_shapes(doc: &Value) -> Vec<(String, String)> {
    doc["x-errors"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(code, entry)| (code.clone(), def_of(&entry["data"])))
        .collect()
}

fn sorted_pairs(mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs.sort();
    pairs
}

#[test]
fn the_meta_keys_are_the_contracts() {
    let doc = schema_doc();
    let exported: BTreeSet<String> = keys(&doc["x-meta"]).into_iter().collect();
    let ours: BTreeSet<String> = MetaKey::ALL
        .iter()
        .map(|key| key.as_str().to_owned())
        .collect();
    assert_eq!(
        exported, ours,
        "every `_meta` key of the contract, and no other"
    );
}

/// The fields of an object are checked whatever order they come in: the walk above holds values
/// as `serde_json` keeps them, in the order they were written, with `preserve_order` on (the schema
/// crate turns it on for the whole build). flowschema before `76bd12f` refused an object whose
/// fields came after one out of their names' order, `{ e, f, g, a, b, c, d }`, and said no
/// mismatch for it (map FS-008). Every rotation of seven fields and their reverse are held here.
#[test]
fn an_object_out_of_its_fields_order_is_checked_as_any_other() {
    use flowschema::Schema;
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let properties: serde_json::Map<String, Value> = names
        .iter()
        .map(|name| ((*name).to_owned(), json!({ "type": "string" })))
        .collect();
    let schema = Schema::new(&json!({
        "type": "object",
        "properties": properties,
        "required": names,
        "additionalProperties": false,
    }));
    let reversed: Vec<&str> = names.iter().rev().copied().collect();
    let rotations = (1..names.len()).map(|by| {
        let mut order = names.to_vec();
        order.rotate_left(by);
        order
    });
    for order in rotations.chain([reversed]) {
        let fields: serde_json::Map<String, Value> = order
            .iter()
            .map(|name| ((*name).to_owned(), json!(name)))
            .collect();
        let kept: Vec<&str> = fields.keys().map(String::as_str).collect();
        assert_eq!(kept, order, "the written order is kept");
        let value = Value::Object(fields);
        assert_eq!(schema.mismatches(&value), Vec::<String>::new(), "{order:?}");
        assert!(schema.matches(&value), "{order:?}: matches agrees");
        let mut short = value;
        short.as_object_mut().unwrap().shift_remove("d");
        assert!(
            !schema.matches(&short),
            "{order:?}: a missing field is refused"
        );
        assert_ne!(schema.mismatches(&short), Vec::<String>::new());
    }
}

/// Examples the schema's export is held to, read by the Rust types the same way: what each takes
/// and what each refuses.
#[test]
fn the_contract_examples_read_the_same() {
    use localixd_contracts::access::{AccessAskParams, AccessAskResult, AccessRefusal};
    use localixd_contracts::ext::harnesses::{HarnessesListResult, HarnessesRefreshResult};
    use localixd_contracts::meta::DaemonMeta;
    let alpha = json!({ "id": "alpha", "name": "Alpha", "state": "ready", "later": 1 });
    let ok = |value: Value| value;
    assert!(
        serde_json::from_value::<HarnessesListResult>(ok(json!({ "harnesses": [alpha] }))).is_ok()
    );
    let sleepy = json!({ "harnesses": [{ "id": "alpha", "name": "Alpha", "state": "sleepy" }] });
    assert!(serde_json::from_value::<HarnessesListResult>(sleepy).is_err());
    assert!(serde_json::from_value::<HarnessesRefreshResult>(json!({ "harnesses": [] })).is_err());
    let meta = json!({ "version": "1", "protocol": 1, "harnesses": [alpha] });
    assert!(serde_json::from_value::<DaemonMeta>(meta.clone()).is_ok());
    assert!(
        serde_json::from_value::<DaemonMeta>(json!({ "version": "1", "harnesses": [] })).is_err()
    );
    let mut fewer = meta;
    fewer["access"] =
        json!({ "device": "phone", "name": "Phone", "decisions": { "sessions.read": "allow" } });
    assert!(
        serde_json::from_value::<DaemonMeta>(fewer).is_err(),
        "every capability is named"
    );
    let ask = json!({
        "device": { "id": "phone", "name": "Phone" },
        "capability": "sessions.prompt",
        "target": { "folder": "/code", "harness": "alpha" },
        "method": "session/prompt",
    });
    assert!(serde_json::from_value::<AccessAskParams>(ask).is_ok());
    assert!(serde_json::from_value::<AccessAskResult>(json!({ "answer": "maybe" })).is_err());
    let refusal = json!({ "capability": "mcp.local", "reason": "timeout" });
    assert!(serde_json::from_value::<AccessRefusal>(refusal).is_ok());
}

/// The extension's advertisement: what the daemon writes is what it reads back, and only a
/// protocol number under `ai.localix/protocol` advertises (anything else is a plain client).
#[test]
fn the_advertisement_is_read_back_and_only_a_protocol_number_advertises() {
    use localixd_contracts::meta::{LOCALIX_PROTOCOL, PROTOCOL, advertised, advertisement};
    let ours = advertisement();
    assert_eq!(
        Value::Object(ours.clone()),
        json!({ PROTOCOL: LOCALIX_PROTOCOL })
    );
    let read = advertised(Some(&ours)).map(u64::from);
    assert_eq!(read, Some(u64::from(LOCALIX_PROTOCOL)));
    assert_eq!(advertised(None), None);
    for other in [
        json!({}),
        json!({ PROTOCOL: true }),
        json!({ PROTOCOL: 0 }),
        json!({ "x/y": 4 }),
    ] {
        let meta = other.as_object().cloned().unwrap();
        assert_eq!(advertised(Some(&meta)), None, "{meta:?}");
    }
}

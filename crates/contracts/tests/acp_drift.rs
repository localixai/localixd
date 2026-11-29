//! Drift between the two copies of ACP v2 the daemon meets (plan risk K1): the Rust schema crate
//! this workspace compiles (`agent-client-protocol-schema`, exact pin) and the TypeScript SDK the
//! web reads (`@agentclientprotocol/sdk`, exact pin; its schema recorded in
//! `schema/acp-sdk/`). They are built from different revisions of the specification, so
//! "the same wire" holds only where their definitions agree.
//!
//! Every definition of both is compared as a shape ([`defs::shape`]). Where they differ is
//! written down in `tests/acp/drift.json`, each with why; this test fails when the measured
//! differences are not exactly the ones written there: a new one (a pin raised on one side, a
//! change in either), or one that went away (the entry is then deleted). Raising both pins to one
//! revision of the specification (plan O4) is what empties the file.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "acp/defs.rs"]
mod defs;

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The ledger of known differences.
fn ledger() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/acp/drift.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The schema crate's pin, as the workspace's manifest names it.
fn rust_pin() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
    let pin = &manifest["workspace"]["dependencies"]["agent-client-protocol-schema"]["version"];
    pin.as_str().unwrap().trim_start_matches('=').to_owned()
}

/// Every definition whose shape differs, or that one side alone has.
fn measured() -> BTreeMap<String, Value> {
    let (rust, ts) = (defs::rust_defs(), defs::ts_defs());
    let mut differ = BTreeMap::new();
    for name in rust.keys().chain(ts.keys()) {
        let entry = match (
            rust.get(name).map(defs::shape),
            ts.get(name).map(defs::shape),
        ) {
            (Some(rust), Some(ts)) if rust == ts => continue,
            (Some(rust), Some(ts)) => json!({ "rust": rust, "ts": ts }),
            (Some(_), None) => json!({ "only": "rust" }),
            (None, Some(_)) => json!({ "only": "ts" }),
            (None, None) => continue,
        };
        differ.insert(name.clone(), entry);
    }
    differ
}

#[test]
fn the_two_schemas_differ_exactly_where_the_ledger_says() {
    let ledger = ledger();
    assert_eq!(
        ledger["rust_schema"],
        json!(rust_pin()),
        "raise the ledger with the Rust pin"
    );
    assert_eq!(
        ledger["ts_sdk"],
        json!(defs::ts_version()),
        "raise the ledger with the recorded TypeScript SDK"
    );
    let written: BTreeMap<String, Value> = ledger["differ"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, entry)| {
            let mut entry = entry.clone();
            let why = entry.as_object_mut().unwrap().remove("why");
            assert!(
                why.as_ref()
                    .and_then(Value::as_str)
                    .is_some_and(|why| !why.is_empty()),
                "{name}: say why"
            );
            (name.clone(), entry)
        })
        .collect();
    let measured = measured();
    let names = |map: &BTreeMap<String, Value>| map.keys().cloned().collect::<Vec<_>>();
    // On a failure, what was measured, to review and write down with why (never unread).
    let said = serde_json::to_string_pretty(&measured).unwrap();
    assert_eq!(
        names(&measured),
        names(&written),
        "the definitions that differ:\n{said}"
    );
    for (name, entry) in &measured {
        assert_eq!(
            Some(entry),
            written.get(name),
            "{name}: the difference changed:\n{said}"
        );
    }
}

#[test]
fn the_comparison_is_not_vacuous() {
    let (rust, ts) = (defs::rust_defs(), defs::ts_defs());
    let same = rust
        .iter()
        .filter(|(name, def)| ts.get(*name).map(defs::shape) == Some(defs::shape(def)))
        .count();
    // Nearly every definition is compared and agrees; a change that made the shapes empty, or
    // the generator reach nothing, would fall far below.
    assert!(same > 250, "only {same} definitions agree");
    let session_update = defs::shape(&rust["SessionUpdate"]);
    assert!(session_update.to_string().contains("\"replay_complete\""));
}

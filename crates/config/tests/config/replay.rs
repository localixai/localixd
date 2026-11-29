//! What the replay of the recorded answers (`recorded`) builds its cases from: the sources the
//! record merges, its machines as facts, and its edits of `access.toml`.

use std::collections::BTreeMap;

use localixd_config::access::AccessConfig;
use localixd_config::resolve::Machine;
use localixd_harness::definition::{HarnessDefinition, Version};
use serde_json::{Value, json};

use super::support::def;

/// What the record had installed (`harnesses.installed.json`): the two definitions of
/// `fixtures/added.json` (a short icon; a plain command, since resolution only carries it), then
/// one that covers a found agent. The record's input, kept as it was recorded.
pub(crate) fn installed() -> Vec<HarnessDefinition> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/added.json");
    let mut installed: Vec<HarnessDefinition> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    installed.push(def(
        json!({ "id": "added", "name": "Added", "argv": ["/agents/added"], "covers": ["twin"] }),
    ));
    installed
}

pub(crate) fn detected() -> Vec<HarnessDefinition> {
    vec![
        def(
            json!({ "id": "found", "name": "Found", "argv": ["/usr/local/bin/found"], "icon": "<svg><script/></svg>" }),
        ),
        def(json!({ "id": "twin", "name": "Twin", "argv": ["twin"] })),
        def(
            json!({ "id": "gone", "name": "Gone", "argv": ["gone"], "requires": [{ "command": "gone", "tested": "1.0.0" }] }),
        ),
    ]
}

pub(crate) fn strings(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect()
}

pub(crate) fn machine(facts: &Value) -> Machine {
    let versions = strings(&facts["versions"])
        .into_iter()
        .map(|(key, version)| {
            let mut parts = key.split('\0').map(str::to_owned);
            let path = parts.next().unwrap();
            ((path, parts.collect()), Version::try_from(version).unwrap())
        })
        .collect();
    Machine {
        env: strings(&facts["env"]),
        found: strings(&facts["found"]),
        versions,
    }
}

/// One recorded edit made to `config`: a device's keys set, a device added or removed, or the
/// defaults' timeout set.
pub(crate) fn apply(config: &mut AccessConfig, change: &Value) {
    let mut value = serde_json::to_value(&*config).unwrap();
    let id = change["id"].as_str().unwrap();
    let devices = value
        .as_object_mut()
        .unwrap()
        .entry("devices")
        .or_insert_with(|| json!({}));
    match change["op"].as_str().unwrap() {
        "set" => {
            if let Some(device) = devices.get_mut(id) {
                for (key, item) in change["value"].as_object().unwrap() {
                    device[key] = item.clone();
                }
            }
        }
        "add" => devices[id] = change["value"].clone(),
        "remove" => {
            devices.as_object_mut().unwrap().remove(id);
        }
        _ => {
            let defaults = value
                .as_object_mut()
                .unwrap()
                .entry("defaults")
                .or_insert_with(|| json!({}));
            defaults["ask_timeout_seconds"] = json!(90);
        }
    }
    *config = serde_json::from_value(value).unwrap();
}

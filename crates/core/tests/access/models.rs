//! The models and generators the access properties are held to (`props.rs`): a decision as
//! the rule reads, a path read apart from the gate, and JSON with `_meta` at any depth.

use localixd_contracts::access::{AskTarget, Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_core::access::boundary::{crossed, crosses};
use localixd_core::access::{Need, decision_for};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Map, Value};

pub(crate) fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

pub(crate) fn decision() -> impl Strategy<Value = Decision> {
    prop_oneof![
        Just(Decision::Allow),
        Just(Decision::Ask),
        Just(Decision::Deny)
    ]
}

pub(crate) fn decisions() -> impl Strategy<Value = Decisions> {
    proptest::array::uniform16(decision()).prop_map(|each| {
        Capability::ALL.into_iter().zip(each).fold(
            Decisions::all(Decision::Deny),
            |all, (capability, decision)| all.with(capability, decision),
        )
    })
}

pub(crate) const FOLDERS: [&str; 4] = ["/w", "/w/a", "/x", "/w/a/b"];
pub(crate) const HARNESSES: [&str; 3] = ["alpha", "beta", "gamma"];

pub(crate) fn id(text: &str) -> HarnessId {
    HarnessId::try_from(text.to_owned()).unwrap()
}

pub(crate) fn grant() -> impl Strategy<Value = DeviceGrant> {
    let folders = proptest::option::of(proptest::sample::subsequence(FOLDERS.to_vec(), 0..3));
    let harnesses = proptest::option::of(proptest::sample::subsequence(HARNESSES.to_vec(), 0..3));
    (decisions(), folders, harnesses).prop_map(|(decisions, folders, harnesses)| DeviceGrant {
        device: DeviceId::try_from("phone".to_owned()).unwrap(),
        name: "phone".to_owned(),
        decisions,
        folders: folders.map(|list| list.into_iter().map(str::to_owned).collect()),
        harnesses: harnesses.map(|list| list.into_iter().map(id).collect()),
    })
}

pub(crate) fn target() -> impl Strategy<Value = AskTarget> {
    let folder = proptest::option::of(proptest::sample::select(
        ["/w", "/w/a/c", "/x/y", "/w2", "/w/a/b"].to_vec(),
    ));
    let harness = proptest::option::of(proptest::sample::select(HARNESSES.to_vec()));
    (folder, harness).prop_map(|(folder, harness)| AskTarget {
        folder: folder.map(str::to_owned),
        harness: harness.map(id),
    })
}

/// The model of one decision, from the rule as written: deny is deny; a target outside the
/// device's folders (by `prefix + "/"`) or harnesses is refused, whatever the capability; an ask
/// already allowed for the connection is allowed.
pub(crate) fn model(
    grant: &DeviceGrant,
    capability: Capability,
    target: &AskTarget,
    allowed: bool,
) -> Decision {
    let decided = grant.decisions.of(capability);
    let folder_in = match (&target.folder, &grant.folders) {
        (Some(folder), Some(folders)) => folders
            .iter()
            .any(|outer| folder == outer || folder.starts_with(&format!("{outer}/"))),
        _ => true,
    };
    let harness_in = match (&target.harness, &grant.harnesses) {
        (Some(harness), Some(harnesses)) => harnesses.contains(harness),
        _ => true,
    };
    if decided == Decision::Deny || !folder_in || !harness_in {
        Decision::Deny
    } else if decided == Decision::Ask && allowed {
        Decision::Allow
    } else {
        decided
    }
}

/// The first need that is not allowed decides a call: its decision, or allow.
pub(crate) fn verdict(grant: &DeviceGrant, needs: &[Need], allowed: bool) -> Decision {
    needs
        .iter()
        .map(|need| decision_for(grant, need, allowed))
        .find(|decision| *decision != Decision::Allow)
        .unwrap_or(Decision::Allow)
}

/// Rewrites `/./`, `//` and `/name/../` away until none is left: a second reading of a path,
/// apart from the gate's walk.
pub(crate) fn rewritten(path: &str) -> String {
    let mut text = format!("{path}/");
    loop {
        let before = text.clone();
        text = text.replace("/./", "/").replace("//", "/");
        if let Some((head, tail)) = text.split_once("/../") {
            let parent = head.rsplit_once('/').map_or("", |(parent, _)| parent);
            text = format!("{parent}/{tail}");
        }
        if text == before {
            break;
        }
    }
    text
}

pub(crate) fn segments() -> impl Strategy<Value = String> {
    let segment = proptest::sample::select(["w", "a", "b", "..", ".", "", "x", "w2"].to_vec());
    proptest::collection::vec(segment, 0..8).prop_map(|parts| format!("/{}", parts.join("/")))
}

pub(crate) fn json() -> impl Strategy<Value = Value> {
    let key = proptest::sample::select(
        [
            "_meta",
            "traceparent",
            "tracestate",
            "baggage",
            "ai.localix/harness",
            "x",
            "v/y",
        ]
        .to_vec(),
    );
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i32>().prop_map(Value::from),
        "[a-z]{0,3}".prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 48, 6, move |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            proptest::collection::vec((key.clone(), inner), 0..5).prop_map(|pairs| Value::Object(
                pairs
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect::<Map<_, _>>()
            )),
        ]
    })
}

/// `value` with every `_meta` taken out.
pub(crate) fn without_meta(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(without_meta).collect()),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(key, _)| *key != "_meta")
                .map(|(key, item)| (key.clone(), without_meta(item)))
                .collect(),
        ),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value.clone(),
    }
}

/// Every `_meta` in `value`: non-empty objects of trace keys alone.
pub(crate) fn metas_hold_trace_keys_alone(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(metas_hold_trace_keys_alone),
        Value::Object(object) => object.iter().all(|(key, item)| {
            if key == "_meta" {
                item.as_object().is_some_and(|meta| {
                    !meta.is_empty()
                        && meta.keys().all(|key| crosses(key))
                        && meta.values().all(metas_hold_trace_keys_alone)
                })
            } else {
                metas_hold_trace_keys_alone(item)
            }
        }),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
    }
}

/// Every trace key of every `_meta` in `input` is in `output` at the same place, its value cut.
pub(crate) fn keeps_what_may_cross(input: &Value, output: &Value) -> bool {
    if input.is_array() != output.is_array() || input.is_object() != output.is_object() {
        return false;
    }
    if let (Value::Array(items), Value::Array(out)) = (input, output) {
        return items
            .iter()
            .zip(out)
            .all(|(item, out)| keeps_what_may_cross(item, out));
    }
    let (Value::Object(object), Value::Object(out)) = (input, output) else {
        return input == output;
    };
    object.iter().all(|(key, item)| {
        if key != "_meta" {
            return out
                .get(key)
                .is_some_and(|kept| keeps_what_may_cross(item, kept));
        }
        let Some(meta) = item.as_object() else {
            return true;
        };
        meta.iter()
            .filter(|(key, _)| crosses(key))
            .all(|(key, value)| {
                out.get("_meta").and_then(|kept| kept.get(key)) == Some(&crossed(value.clone()))
            })
    })
}

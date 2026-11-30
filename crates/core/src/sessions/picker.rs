//! The daemon's one model picker: grouped by harness, the session's own with its live options and,
//! while the session is still empty (`switchable`), every other harness that can run here with the
//! options it last reported, each value `<harness>/<model>`; choosing one of another harness moves
//! the session there (`moves.rs`). A client that knows nothing of harnesses draws it as the model
//! choice it always had. The harness's other options follow as it gave them.
//!
//! What a harness last reported is what this run learned (`Learned`), starting from the store's
//! facts of earlier runs, which the core is handed at boot (`Boot::facts`).
//!
//! Each client is shown the picker its device may use (S1): another harness's group only where
//! the gate would let it start a session (`sessions.start` there, in the session's folder), so a
//! value it is offered is never refused `-32003` (`shown_to`, `note_for`).

use std::collections::BTreeMap;

use localixd_contracts::access::{AskTarget, Capability, Decision};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::meta::HARNESS;
use localixd_contracts::store::HarnessFacts;
use serde_json::{Value, json};

use crate::access::{Need, decision_for};
use crate::harnesses::Pool;
use crate::{ConnId, World};

/// The id of the daemon's picker: the standard id and category a client already draws.
pub(crate) const PICKER_ID: &str = "model";

/// The options each harness last reported, this run or (until it reports) an earlier one.
pub(crate) type Learned = BTreeMap<HarnessId, Vec<Value>>;

impl super::Sessions {
    /// Sessions that know what earlier runs learned of each harness's options and commands.
    #[must_use]
    pub fn remembering(facts: &BTreeMap<HarnessId, HarnessFacts>) -> Self {
        let learned = facts.iter().filter_map(|(harness, facts)| {
            let options = serde_json::to_value(facts.options.as_ref()?).ok()?;
            Some((harness.clone(), options.as_array()?.clone()))
        });
        Self {
            learned: learned.collect(),
            learning: super::learning::Learning::remembering(facts),
            commands: super::commands::Commands::remembering(facts),
            ..Self::default()
        }
    }
}

/// A harness's own model choice: the select it marks `model`, or one named so with no category.
pub(crate) fn model_option(options: &[Value]) -> Option<&Value> {
    model_of(options)
}

fn model_of(options: &[Value]) -> Option<&Value> {
    let selects = || options.iter().filter(|option| option["type"] == "select");
    selects()
        .find(|option| option["category"] == "model")
        .or_else(|| {
            selects().find(|option| option["category"].is_null() && option["configId"] == "model")
        })
}

/// `<harness>/<model>`, or the harness alone (`contracts`' `modelValue`).
fn model_value(harness: &HarnessId, model: Option<&str>) -> String {
    model.map_or_else(
        || harness.as_str().to_owned(),
        |model| format!("{}/{model}", harness.as_str()),
    )
}

/// A picker's value read back: its harness and, after the first `/`, the model (`model_value`).
pub(crate) fn split(value: &str) -> (&str, Option<&str>) {
    value
        .split_once('/')
        .map_or((value, None), |(harness, model)| (harness, Some(model)))
}

/// Whether the presented picker offers `value`: the select's options are the values the session
/// takes, and a value it does not offer is refused (ACP session config options).
pub(crate) fn offers(picker: &Value, value: &str) -> bool {
    picker["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["options"].as_array().into_iter().flatten())
        .any(|option| option["value"] == value)
}

/// A select's choices without groups; a grouped choice keeps its group's name in front.
fn choices(select: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for entry in select["options"].as_array().into_iter().flatten() {
        let Some(group) = entry.get("groupId").and(entry["options"].as_array()) else {
            out.push(entry.clone());
            continue;
        };
        let prefix = entry["name"].as_str().unwrap_or_default();
        for option in group {
            let mut named = option.clone();
            let name = option["name"].as_str().unwrap_or_default();
            named["name"] = format!("{prefix} · {name}").into();
            out.push(named);
        }
    }
    out
}

/// The name clients are shown for a harness.
pub(crate) fn name_of(pool: &Pool, harness: &HarnessId) -> String {
    pool.entry(harness).map_or_else(
        || harness.as_str().to_owned(),
        |entry| entry.summary.name.clone(),
    )
}

/// `{ "ai.localix/harness": { id, name } }`: what a client may know of a session's harness.
pub(crate) fn harness_meta(pool: &Pool, harness: &HarnessId) -> Value {
    json!({ HARNESS: { "id": harness.as_str(), "name": name_of(pool, harness) } })
}

/// One harness's group: its models, each valued `<harness>/<model>`, or the harness alone.
fn group(pool: &Pool, harness: &HarnessId, options: Option<&[Value]>) -> Value {
    let name = name_of(pool, harness);
    let models: Vec<Value> = match options.and_then(model_of) {
        Some(model) => choices(model)
            .into_iter()
            .map(|mut option| {
                let value = model_value(harness, option["value"].as_str());
                option["value"] = value.into();
                option
            })
            .collect(),
        None => vec![json!({ "value": model_value(harness, None), "name": name })],
    };
    json!({
        "groupId": harness.as_str(),
        "name": name,
        "options": models,
        "_meta": { HARNESS: { "id": harness.as_str(), "name": name } },
    })
}

/// What a client sees of a session's options: the picker first, then the harness's others.
pub(crate) fn present(
    pool: &Pool,
    learned: &Learned,
    (harness, options): (&HarnessId, &[Value]),
    switchable: bool,
) -> Vec<Value> {
    let model = model_of(options);
    let mut groups = vec![group(pool, harness, Some(options))];
    if switchable {
        let others = pool
            .entries()
            .iter()
            .filter(|entry| entry.launch.is_some() && entry.summary.id != *harness);
        for other in others {
            let id = &other.summary.id;
            groups.push(group(pool, id, learned.get(id).map(Vec::as_slice)));
        }
    }
    let current = model.and_then(|model| model["currentValue"].as_str());
    let picker = json!({
        "configId": PICKER_ID,
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": model_value(harness, current),
        "options": groups,
    });
    let rest = options
        .iter()
        .filter(|option| Some(*option) != model && option["configId"] != PICKER_ID)
        .cloned();
    std::iter::once(picker).chain(rest).collect()
}

/// A session's options as `conn`'s device is shown them: the picker's groups of other harnesses
/// kept only where the device may start a session in `folder` (its own harness's group, the
/// first, always). A connection no longer known is shown nothing more than it was.
pub(crate) fn shown_to(world: &World, conn: ConnId, folder: &str, options: &mut Value) {
    let Some(grant) = world.peers().get(conn).map(crate::Peer::grant) else {
        return;
    };
    let Some(picker) = options
        .as_array_mut()
        .and_then(|options| options.first_mut())
        .filter(|picker| picker["configId"] == PICKER_ID)
    else {
        return;
    };
    let Some(groups) = picker["options"].as_array_mut() else {
        return;
    };
    let mut first = true;
    groups.retain(|group| {
        let own = std::mem::replace(&mut first, false);
        let harness = group["groupId"]
            .as_str()
            .and_then(|id| HarnessId::try_from(id.to_owned()).ok());
        let need = Need {
            capability: Capability::SessionsStart,
            target: AskTarget {
                folder: Some(folder.to_owned()),
                harness,
            },
        };
        own || decision_for(grant, &need, false) != Decision::Deny
    });
}

/// A session update as `conn`'s device is shown it: a `config_option_update`'s picker as
/// [`shown_to`] narrows it, any other update as it is.
pub(crate) fn note_for(world: &World, conn: ConnId, folder: &str, note: &Value) -> Value {
    let mut note = note.clone();
    if note["update"]["sessionUpdate"] == "config_option_update" {
        shown_to(world, conn, folder, &mut note["update"]["configOptions"]);
    }
    note
}

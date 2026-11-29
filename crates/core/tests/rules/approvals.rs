//! `ai.localix/approvals`: `false` on each value of a mode option under which the agent acts
//! without asking (`alpha`'s `yolo`), in the `session/new` answer and a `config_option_update`
//! the harness sends (both presented by `state_of`, as every answer with options is); never on
//! another option's value.

use serde_json::{Value, json};

use crate::rig::Rig;

fn options(mode: &str) -> Value {
    json!([
        { "configId": "mode", "name": "Mode", "category": "mode", "type": "select",
          "currentValue": mode, "options": [
            { "value": "ask", "name": "Ask" },
            { "value": "yolo", "name": "Yolo", "_meta": { "vendor/x": 1 } },
          ] },
        { "configId": "style", "name": "Style", "type": "select", "currentValue": "yolo",
          "options": [{ "value": "yolo", "name": "Yolo" }] },
    ])
}

/// The marks on each value of the presented options after the picker: `(option, value, meta)`.
fn marks(presented: &Value) -> Vec<(String, String, Value)> {
    let mut marks = Vec::new();
    for option in presented.as_array().unwrap().iter().skip(1) {
        for value in option["options"].as_array().unwrap() {
            marks.push((
                option["configId"].as_str().unwrap().to_owned(),
                value["value"].as_str().unwrap().to_owned(),
                value.get("_meta").cloned().unwrap_or(Value::Null),
            ));
        }
    }
    marks
}

fn expected() -> Vec<(String, String, Value)> {
    let row = |option: &str, value: &str, meta: Value| (option.to_owned(), value.to_owned(), meta);
    vec![
        row("mode", "ask", Value::Null),
        // The harness's own key is cut at the boundary (D4); the daemon's is added after.
        row("mode", "yolo", json!({ "ai.localix/approvals": false })),
        row("style", "yolo", Value::Null),
    ]
}

#[test]
fn an_unguarded_mode_value_is_marked_wherever_the_options_are_presented() {
    let mut rig = Rig::ruled(crate::rules());
    let me = rig.owner();
    let made = rig.new_session_with(me, &options("ask"));
    assert_eq!(marks(&made["configOptions"]), expected(), "session/new");

    let update =
        json!({ "sessionUpdate": "config_option_update", "configOptions": options("yolo") });
    rig.harness_says("h-1", &update);
    let told = rig.notes(me, "session/update");
    let told = told
        .iter()
        .find(|note| note["update"]["sessionUpdate"] == "config_option_update")
        .unwrap();
    assert_eq!(
        marks(&told["update"]["configOptions"]),
        expected(),
        "update"
    );
}

#[test]
fn a_harness_without_unguarded_modes_has_no_mark() {
    let mut rig = Rig::new();
    let me = rig.owner();
    let made = rig.new_session_with(me, &options("ask"));
    assert!(
        marks(&made["configOptions"])
            .iter()
            .all(|(_, _, meta)| meta.is_null())
    );
}

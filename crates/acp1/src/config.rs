//! Config options, modes and commands between the versions. v2 renames an option's `id` to
//! `configId` and a group's `group` to `groupId` ("Consistent ID naming"), drops the modes API for
//! a `mode`-category option ("Session modes become config options"), and tags each command and
//! its input with a `type` ("Slash commands"). v1 offers boolean options only to a client that
//! advertised `session.configOptions.boolean` (`protocol_v1_session-config-options`, "Boolean
//! config options").

use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use serde_json::{Value, json};

/// The `configId` of the mode option made from a v1 harness's `modes`: a prefix no agent uses.
pub(crate) const MODE_ID: &str = "lxd1-mode";

/// A v2 option for v1, `None` when v1 cannot say it: another type, or a boolean to a client that
/// did not advertise them.
pub(crate) fn option_down(option: &Value, booleans: bool, lost: &mut Vec<Loss>) -> Option<Value> {
    match json::text(option, "type") {
        Some("select") => {}
        Some("boolean") if booleans => {}
        Some("boolean") => {
            lost.push(Loss::new("configOptions.boolean", Reason::NoCapability));
            return None;
        }
        Some(_) | None => {
            lost.push(Loss::new("configOptions.type", Reason::UnknownValue));
            return None;
        }
    }
    let mut map = json::object(option.clone());
    json::rename(&mut map, "configId", "id");
    rename_groups(&mut map, "groupId", "group");
    Some(Value::Object(map))
}

/// v2 options for v1.
pub(crate) fn options_down(options: &[Value], booleans: bool, lost: &mut Vec<Loss>) -> Vec<Value> {
    options
        .iter()
        .filter_map(|option| option_down(option, booleans, lost))
        .collect()
}

/// v1 options for v2; a select with no values is dropped (v2 asks at least one).
pub(crate) fn options_up(options: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(options) = options.as_array() else {
        return Vec::new();
    };
    options
        .iter()
        .filter_map(|option| {
            let empty = json::text(option, "type") == Some("select")
                && option
                    .get("options")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty);
            if empty {
                lost.push(Loss::new("configOptions.options", Reason::EmptyContent));
                return None;
            }
            let mut map = json::object(option.clone());
            json::rename(&mut map, "id", "configId");
            rename_groups(&mut map, "group", "groupId");
            Some(Value::Object(map))
        })
        .collect()
}

/// Renames each select group's id key.
fn rename_groups(option: &mut Object, from: &str, to: &str) {
    if let Some(Value::Array(items)) = option.get_mut("options") {
        for item in items {
            if let Value::Object(group) = item {
                json::rename(group, from, to);
            }
        }
    }
}

/// The session's mode option: the first `select` of category `mode` (v2 "Session modes become
/// config options").
pub(crate) fn mode_option(options: &[Value]) -> Option<&Value> {
    options.iter().find(|option| {
        json::text(option, "category") == Some("mode")
            && json::text(option, "type") == Some("select")
    })
}

/// The values of a select option, its groups flattened.
fn values(option: &Value) -> Vec<&Value> {
    let Some(items) = option.get("options").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .flat_map(|item| match item.get("options").and_then(Value::as_array) {
            Some(grouped) => grouped.iter().collect(),
            None => vec![item],
        })
        .collect()
}

/// v1's `modes` (`v1.schema.json` `$defs/SessionModeState`) made from v2 options' mode option.
pub(crate) fn modes_down(options: &[Value]) -> Option<Value> {
    let option = mode_option(options)?;
    let current = json::get(option, "currentValue")?.clone();
    let available: Vec<Value> = values(option)
        .into_iter()
        .map(|value| {
            let mut mode = Object::new();
            mode.insert("id".into(), value.get("value").cloned().unwrap_or_default());
            mode.insert(
                "name".into(),
                value.get("name").cloned().unwrap_or_default(),
            );
            json::carry(value, &mut mode, "description");
            Value::Object(mode)
        })
        .collect();
    Some(json!({ "currentModeId": current, "availableModes": available }))
}

/// A v2 mode option made from a v1 harness's `modes`, `None` when it has no modes.
pub(crate) fn mode_option_up(modes: &Value) -> Option<Value> {
    let current = json::get(modes, "currentModeId")?.clone();
    let available = modes.get("availableModes")?.as_array()?;
    if available.is_empty() {
        return None;
    }
    let values: Vec<Value> = available
        .iter()
        .map(|mode| {
            let mut value = Object::new();
            value.insert("value".into(), mode.get("id").cloned().unwrap_or_default());
            value.insert("name".into(), mode.get("name").cloned().unwrap_or_default());
            json::carry(mode, &mut value, "description");
            Value::Object(value)
        })
        .collect();
    Some(json!({
        "configId": MODE_ID, "name": "Mode", "category": "mode", "type": "select",
        "currentValue": current, "options": values,
    }))
}

/// Sets the current value of the option `config_id`; says whether there was one.
pub(crate) fn set_value(options: &mut [Value], config_id: &str, value: Value) -> bool {
    let found = options
        .iter_mut()
        .find(|option| json::text(option, "configId") == Some(config_id));
    match found {
        Some(Value::Object(option)) => {
            option.insert("currentValue".into(), value);
            true
        }
        Some(_) | None => false,
    }
}

/// v2 commands for v1: only `type: "command"` entries, whose discriminators are removed; a client
/// that does not know a command's type must not show it (v2 "Slash commands"). An input of
/// another type than `text` is dropped.
pub(crate) fn commands_down(commands: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(commands) = commands.as_array() else {
        return Vec::new();
    };
    commands
        .iter()
        .filter_map(|command| {
            if json::text(command, "type") != Some("command") {
                lost.push(Loss::new("availableCommands.type", Reason::UnknownValue));
                return None;
            }
            let mut map = json::object(command.clone());
            map.remove("type");
            match map.remove("input") {
                Some(input) if json::text(&input, "type") == Some("text") => {
                    let mut input = json::object(input);
                    input.remove("type");
                    map.insert("input".into(), Value::Object(input));
                }
                Some(Value::Null) | None => {}
                Some(_) => lost.push(Loss::new("availableCommands.input", Reason::UnknownValue)),
            }
            Some(Value::Object(map))
        })
        .collect()
}

/// v1 commands for v2: `type: "command"` on each and `type: "text"` on its input.
pub(crate) fn commands_up(commands: &Value) -> Vec<Value> {
    let Some(commands) = commands.as_array() else {
        return Vec::new();
    };
    commands
        .iter()
        .map(|command| {
            let mut map = json::object(command.clone());
            map.insert("type".into(), "command".into());
            if let Some(Value::Object(mut input)) = map.remove("input") {
                input.insert("type".into(), "text".into());
                map.insert("input".into(), Value::Object(input));
            }
            Value::Object(map)
        })
        .collect()
}

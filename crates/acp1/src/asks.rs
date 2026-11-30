//! Questions an agent puts to a client, between the versions. A permission request: v1 carries a
//! bare `toolCall`, v2 a required `title`, an optional `description` and a `subject` (ACP v2
//! migration, "Permission requests"); option kinds are closed in v1, open in v2. An elicitation
//! keeps its shape but v2 drops `pattern` on string properties ("Elicitation").

use crate::caps::ClientCaps;
use crate::ids::{Ids, Made};
use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use crate::tools;
use serde_json::{Value, json};

/// v1's permission option kinds (`v1.schema.json` `$defs/PermissionOptionKind`, closed).
const V1_OPTION_KINDS: [&str; 4] = ["allow_once", "allow_always", "reject_once", "reject_always"];

/// The title of a v2 permission request made from a v1 one whose tool call has none.
const PERMISSION_TITLE: &str = "Permission requested";

/// The core's v2 permission request for a v1 client, `None` when none of its options can be said
/// (then the core is answered `cancelled`, as a client declining by policy would). The tool call
/// is the `tool_call` subject's; else one is made from the subject's `toolCallId` or a new id,
/// with the request's `title` (and a `command` subject's command) as its title.
pub(crate) fn permission_down(
    params: &Value,
    caps: ClientCaps,
    ids: &mut Ids,
    lost: &mut Vec<Loss>,
) -> Option<Value> {
    let options = options_down(params.get("options").unwrap_or(&Value::Null), lost);
    if options.is_empty() {
        return None;
    }
    let title = json::text(params, "title").unwrap_or(PERMISSION_TITLE);
    let subject = params.get("subject").cloned().unwrap_or_default();
    let call = match json::text(&subject, "type") {
        Some("tool_call") => {
            let call = subject.get("toolCall").cloned().unwrap_or_default();
            Value::Object(tools::tool_call_down(call, false, caps, lost))
        }
        Some("command") => {
            let id = json::text(&subject, "toolCallId")
                .map_or_else(|| ids.make(Made::ToolCall), str::to_owned);
            let command = json::text(&subject, "command").unwrap_or_default();
            json!({ "toolCallId": id, "title": format!("{title}: {command}"), "kind": "execute" })
        }
        Some(_) | None => {
            let id = json::text(&subject, "toolCallId")
                .map_or_else(|| ids.make(Made::ToolCall), str::to_owned);
            json!({ "toolCallId": id, "title": title })
        }
    };
    if json::get(params, "description").is_some() {
        lost.push(Loss::new(
            "session/request_permission.description",
            Reason::NotInVersion,
        ));
    }
    let mut map = Object::new();
    json::carry(params, &mut map, "sessionId");
    map.insert("toolCall".into(), call);
    map.insert("options".into(), options.into());
    json::carry(params, &mut map, "_meta");
    Some(Value::Object(map))
}

/// Options a v1 client can be shown.
fn options_down(options: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(options) = options.as_array() else {
        return Vec::new();
    };
    options
        .iter()
        .filter(|option| {
            let known =
                json::text(option, "kind").is_some_and(|kind| V1_OPTION_KINDS.contains(&kind));
            if !known {
                lost.push(Loss::new(
                    "session/request_permission.options",
                    Reason::UnknownValue,
                ));
            }
            known
        })
        .cloned()
        .collect()
}

/// A v1 harness's permission request for the core: `title` from the tool call's, else a fixed
/// wording; the tool call as a `tool_call` subject. `None` when it offers no option (v2 asks at
/// least one; the harness is answered `cancelled`).
pub(crate) fn permission_up(params: &Value, lost: &mut Vec<Loss>) -> Option<Value> {
    let options = params.get("options").and_then(Value::as_array)?;
    if options.is_empty() {
        return None;
    }
    let call = params.get("toolCall").cloned().unwrap_or_default();
    let title = json::text(&call, "title")
        .unwrap_or(PERMISSION_TITLE)
        .to_owned();
    let call = tools::tool_call_up(call, lost);
    let mut map = Object::new();
    json::carry(params, &mut map, "sessionId");
    map.insert("title".into(), title.into());
    map.insert(
        "subject".into(),
        json!({ "type": "tool_call", "toolCall": call }),
    );
    map.insert("options".into(), options.clone().into());
    json::carry(params, &mut map, "_meta");
    Some(Value::Object(map))
}

/// The answer to a permission request that could not be put: `cancelled`.
pub(crate) fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

/// The core's v2 permission answer for a v1 harness: an outcome v1 does not have is `cancelled`
/// (v2 "Permission requests": an unknown outcome is never approval).
pub(crate) fn outcome_down(result: Value) -> Value {
    let known = result
        .get("outcome")
        .and_then(|outcome| json::text(outcome, "outcome"))
        .is_some_and(|outcome| matches!(outcome, "cancelled" | "selected"));
    if known { result } else { cancelled() }
}

/// A v1 harness's elicitation for the core: `pattern` dropped from each string property.
pub(crate) fn elicitation_up(params: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(params);
    if let Some(Value::Object(schema)) = map.get_mut("requestedSchema")
        && let Some(Value::Object(properties)) = schema.get_mut("properties")
    {
        for property in properties.values_mut() {
            if let Value::Object(property) = property
                && property.remove("pattern").is_some()
            {
                lost.push(Loss::new("elicitation/create.pattern", Reason::Pattern));
            }
        }
    }
    Value::Object(map)
}

/// The core's v2 elicitation answer for a v1 harness: accepted values v1 cannot hold (any JSON
/// in v2; a string, number, boolean or list of strings in v1, `$defs/ElicitationContentValue`)
/// are dropped.
pub(crate) fn elicitation_answer_down(result: Value, lost: &mut Vec<Loss>) -> Value {
    let mut map = json::object(result);
    if let Some(Value::Object(content)) = map.get_mut("content") {
        let before = content.len();
        content.retain(|_, value| v1_value(value));
        if content.len() < before {
            lost.push(Loss::new(
                "elicitation/create.content",
                Reason::UnknownValue,
            ));
        }
    }
    Value::Object(map)
}

/// Whether v1 can hold an accepted elicitation value.
fn v1_value(value: &Value) -> bool {
    value.is_string()
        || value.is_number()
        || value.is_boolean()
        || value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
}

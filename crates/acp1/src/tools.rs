//! Tool calls between the versions (ACP v2 migration, "Tool calls"): v1 creates one with
//! `tool_call` and patches it with `tool_call_update`, where `null` means unchanged; v2 has one
//! upsert, `tool_call_update`, where `null` clears. Fields keep their names; v2's status and kind
//! enums are open and add `paused` and `cancelled`, and v2 adds `capabilities`.

use crate::caps::ClientCaps;
use crate::content;
use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use serde_json::Value;

/// v1's tool kinds (`v1.schema.json` `$defs/ToolKind`, closed).
const V1_KINDS: [&str; 10] = [
    "read",
    "edit",
    "delete",
    "move",
    "search",
    "execute",
    "think",
    "fetch",
    "switch_mode",
    "other",
];

/// A v1 tool call (`$defs/ToolCall`) or update (`$defs/ToolCallUpdate`) as v2's
/// `ToolCallUpdate` fields: `null`s dropped (v1's `null` is omission, v2's a clear), content and
/// locations carried over.
pub(crate) fn tool_call_up(call: Value, lost: &mut Vec<Loss>) -> Object {
    let mut map = json::object(call);
    json::drop_nulls(&mut map);
    if let Some(Value::Array(items)) = map.remove("content") {
        let items: Vec<Value> = items
            .into_iter()
            .filter_map(|item| content::tool_content_up(item, lost))
            .collect();
        map.insert("content".into(), items.into());
    }
    if let Some(Value::Array(places)) = map.remove("locations") {
        let places: Vec<Value> = places
            .into_iter()
            .map(|place| content::location_up(place, lost))
            .collect();
        map.insert("locations".into(), places.into());
    }
    map
}

/// A v2 `ToolCallUpdate` as v1 fields: a `tool_call` when `first` (its `title` required, the id
/// when the update has none), else a `tool_call_update`. A `null` clear is omitted (v1 cannot say
/// it); `paused` is said `pending` and `cancelled` `failed` (v2 "Tool calls": the statuses v2
/// added), another status is omitted and another kind is `other`; `capabilities` is dropped
/// (v1 has no `tool_call/cancel`).
pub(crate) fn tool_call_down(
    call: Value,
    first: bool,
    caps: ClientCaps,
    lost: &mut Vec<Loss>,
) -> Object {
    let mut map = json::object(call);
    let cleared = map
        .iter()
        .any(|(key, value)| value.is_null() && key != "toolCallId");
    if cleared && !first {
        lost.push(Loss::new("tool_call_update", Reason::NullClear));
    }
    json::drop_nulls(&mut map);
    if map.remove("capabilities").is_some() {
        lost.push(Loss::new(
            "tool_call_update.capabilities",
            Reason::NotInVersion,
        ));
    }
    if let Some(status) = map.remove("status") {
        match status_down(&status) {
            Some(said) => {
                map.insert("status".into(), said.into());
            }
            None => lost.push(Loss::new("tool_call_update.status", Reason::UnknownValue)),
        }
    }
    let unknown_kind = map
        .get("kind")
        .is_some_and(|kind| !kind.as_str().is_some_and(|kind| V1_KINDS.contains(&kind)));
    if unknown_kind {
        map.insert("kind".into(), "other".into());
        lost.push(Loss::new("tool_call_update.kind", Reason::UnknownValue));
    }
    if let Some(Value::Array(items)) = map.remove("content") {
        let items: Vec<Value> = items
            .into_iter()
            .filter_map(|item| content::tool_content_down(item, caps, lost))
            .collect();
        map.insert("content".into(), items.into());
    }
    if first && !map.get("title").is_some_and(Value::is_string) {
        let id = map.get("toolCallId").cloned().unwrap_or_default();
        map.insert("title".into(), id);
    }
    map
}

/// A v2 tool call status as v1 says it, `None` for one v1 cannot say.
fn status_down(status: &Value) -> Option<&'static str> {
    match status.as_str()? {
        "pending" | "paused" => Some("pending"),
        "in_progress" => Some("in_progress"),
        "completed" => Some("completed"),
        "failed" | "cancelled" => Some("failed"),
        _ => None,
    }
}

/// Whether a v2 status ends the tool call (v2 "Tool calls": `completed`, `failed`, `cancelled`).
pub(crate) fn finished(call: &Value) -> bool {
    matches!(
        json::text(call, "status"),
        Some("completed" | "failed" | "cancelled")
    )
}

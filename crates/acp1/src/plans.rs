//! Plans for a v1 client (ACP v2 migration, "Plans"): v2 sends only identified plan operations;
//! v1 has them for a client that advertised `plan` and the legacy `plan` checklist for the rest
//! (`protocol_v1_initialization`, "Plan operations"). v1's entry priority and status are closed
//! (`v1.schema.json` `$defs/PlanEntryPriority`, `PlanEntryStatus`); v2's are open and add
//! `cancelled`.

use crate::json::{self, Object};
use crate::step::{Loss, Reason};
use serde_json::{Value, json};

/// v1's plan entry priorities.
const V1_PRIORITIES: [&str; 3] = ["high", "medium", "low"];

/// v1's plan entry statuses.
const V1_STATUSES: [&str; 3] = ["pending", "in_progress", "completed"];

/// A v2 `plan_update` for a v1 client: as is to one that advertised `plan`, else its `items` as
/// the legacy checklist; a `markdown` plan only with `plan`. An entry whose priority or status
/// v1 cannot say is dropped.
pub(crate) fn plan_down(update: Value, plan_ops: bool, lost: &mut Vec<Loss>) -> Vec<Value> {
    let plan = update.get("plan").cloned().unwrap_or_default();
    match json::text(&plan, "type") {
        Some("items") => {
            let entries = entries_down(plan.get("entries").unwrap_or(&Value::Null), lost);
            let mut map = Object::new();
            if plan_ops {
                let mut items = json::object(plan);
                items.insert("entries".into(), entries.into());
                map.insert("sessionUpdate".into(), "plan_update".into());
                map.insert("plan".into(), Value::Object(items));
            } else {
                map.insert("sessionUpdate".into(), "plan".into());
                map.insert("entries".into(), entries.into());
            }
            json::carry(&update, &mut map, "_meta");
            vec![Value::Object(map)]
        }
        Some("markdown") if plan_ops => vec![update],
        Some("markdown") => {
            lost.push(Loss::new("plan_update.markdown", Reason::NoCapability));
            Vec::new()
        }
        Some(_) | None => {
            lost.push(Loss::new("plan_update.type", Reason::UnknownValue));
            Vec::new()
        }
    }
}

/// A v2 `plan_removed` for a v1 client: as is with `plan`, else the legacy checklist emptied
/// (an empty `entries` list empties a checklist, "Plans").
pub(crate) fn removed_down(update: Value, plan_ops: bool) -> Vec<Value> {
    if plan_ops {
        return vec![update];
    }
    vec![json!({ "sessionUpdate": "plan", "entries": [] })]
}

/// Entries v1 can say.
fn entries_down(entries: &Value, lost: &mut Vec<Loss>) -> Vec<Value> {
    let Some(entries) = entries.as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter(|entry| {
            let known = json::text(entry, "priority").is_some_and(|it| V1_PRIORITIES.contains(&it))
                && json::text(entry, "status").is_some_and(|it| V1_STATUSES.contains(&it));
            if !known {
                lost.push(Loss::new("plan.entries", Reason::UnknownValue));
            }
            known
        })
        .cloned()
        .collect()
}

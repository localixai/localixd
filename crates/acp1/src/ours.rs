//! Our notifications for a v1 client, for v2 updates v1's schema has no kind for (D3): a
//! command's output (`ai.localix/terminals`) and what runs in a session (`ai.localix/state`).
//! Each goes only to a client that advertised its marker under `clientCapabilities._meta`; any
//! other client hears of them nothing, as before the markers.

use crate::caps::ClientCaps;
use crate::json::{self, Object};
use localixd_contracts::ext::notifications::{Notify, SessionStateNote, SessionTerminalNote};
use localixd_contracts::frame::ToClient;
use serde_json::Value;

/// The notification of ours a `session/update` (`params`, whose `update` is `update`) becomes for
/// a client with `caps`, or `None` when it is said as v1, or not at all.
pub(crate) fn said(caps: ClientCaps, params: &Value, update: &Value) -> Option<ToClient> {
    match json::text(update, "sessionUpdate") {
        // Carried unchanged: the update is ours to say whole.
        Some("terminal_update" | "terminal_output_chunk") if caps.terminals => {
            Some(ToClient::Notify {
                method: SessionTerminalNote::NAME,
                params: params.clone(),
            })
        }
        Some("state_update") if caps.state => state(params, update),
        Some(_) | None => None,
    }
}

/// A `state_update` as `_ai.localix/session/state`: its state, stop reason and background as the
/// harness said them, and the `session/update`'s own `_meta` (its cursor). A `background` not
/// reported stays absent, which v2 reads as not reported, never as nothing running. An update
/// with no state is v2's to refuse, and is said to nobody here.
fn state(params: &Value, update: &Value) -> Option<ToClient> {
    let state = json::get(update, "state").filter(|state| state.is_string())?;
    let mut said = Object::new();
    json::carry(params, &mut said, "sessionId");
    said.insert("state".into(), state.clone());
    if let Some(reason) = json::get(update, "stopReason").filter(|reason| reason.is_string()) {
        said.insert("stopReason".into(), reason.clone());
    }
    if let Some(Value::Array(work)) = json::get(update, "background") {
        // Each item unchanged; one that is not an object is no `BackgroundWork` of v2's.
        let items: Vec<Value> = work
            .iter()
            .filter(|item| item.is_object())
            .cloned()
            .collect();
        said.insert("background".into(), items.into());
    }
    if let Some(meta) = json::get(params, "_meta").filter(|meta| meta.is_object()) {
        said.insert("_meta".into(), meta.clone());
    }
    Some(ToClient::Notify {
        method: SessionStateNote::NAME,
        params: Value::Object(said),
    })
}

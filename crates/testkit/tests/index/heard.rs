//! What a test reads back of the driven daemon: lists, whole listings, what a client heard.

use localixd_contracts::frame::ToClient;
use localixd_core::ConnId;
use serde_json::{Value, json};

use crate::driver::Daemon;

impl Daemon {
    /// `session/list` with `params`.
    pub(crate) fn list(&mut self, conn: ConnId, params: Value) -> Value {
        self.request(conn, "session/list", params).unwrap()
    }

    /// Every page of `session/list`.
    pub(crate) fn list_all(&mut self, conn: ConnId) -> Vec<Value> {
        let (mut all, mut cursor) = (Vec::new(), None::<String>);
        loop {
            let params = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let page = self.list(conn, params);
            all.extend(page["sessions"].as_array().cloned().unwrap_or_default());
            match page["nextCursor"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => return all,
            }
        }
    }

    /// Every notification `method` a client heard, its params, in order.
    pub(crate) fn heard(&self, conn: ConnId, method: &str) -> Vec<Value> {
        self.sent
            .iter()
            .filter_map(|(to, frame)| {
                let ToClient::Notify { method: of, params } = frame else {
                    return None;
                };
                (*to == conn && *of == method).then(|| params.clone())
            })
            .collect()
    }

    /// Every `_ai.localix/sessions/changed` a client heard.
    pub(crate) fn changes(&self, conn: ConnId) -> Vec<Value> {
        self.heard(conn, "_ai.localix/sessions/changed")
    }
}

/// The `ai.localix/turn` state of a list entry.
pub(crate) fn turn_of(entry: &Value) -> &str {
    entry["_meta"]["ai.localix/turn"]["state"]
        .as_str()
        .unwrap_or("")
}

/// The `ai.localix/list` of a page.
pub(crate) fn meta_of(page: &Value) -> &Value {
    &page["_meta"]["ai.localix/list"]
}

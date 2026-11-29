//! The rig's sessions and turns: a session made in `alpha`, and turns its harness runs, saying
//! what the test likes in the `_meta` of its updates and of its answer to `session/prompt`, as a
//! harness does in the daemon.

use localixd_contracts::frame::{AskId, Inbound};
use localixd_core::{ConnId, Input};
use serde_json::{Value, json};

use super::Rig;

impl Rig {
    fn take(&mut self, method: &str) -> AskId {
        let at = self.asked.iter().position(|(_, of)| *of == method).unwrap();
        self.asked.remove(at).0
    }

    fn harness_answers(&mut self, ask: AskId, result: Value) {
        let conn = self.harness.unwrap();
        self.feed(Input::from_harness(
            conn,
            Inbound::Answer {
                ask,
                result: Ok(result),
            },
        ));
    }

    /// The harness's `session/update` of its session `theirs`.
    pub(crate) fn harness_says(&mut self, theirs: &str, update: &Value) {
        let conn = self.harness.unwrap();
        let params = json!({ "sessionId": theirs, "update": update });
        self.feed(Input::from_harness(
            conn,
            Inbound::Notification {
                method: "session/update".to_owned(),
                params,
            },
        ));
    }

    /// A session made in `alpha`: the daemon's id.
    pub(crate) fn new_session(&mut self, conn: ConnId) -> Value {
        self.new_session_with(conn, &json!([]))["sessionId"].clone()
    }

    /// A session made in `alpha`, its harness answering with `options`: the whole answer.
    pub(crate) fn new_session_with(&mut self, conn: ConnId, options: &Value) -> Value {
        let req = self.request(
            conn,
            "session/new",
            json!({ "cwd": "/work", "mcpServers": [] }),
        );
        let asked = self.take("session/new");
        self.harness_answers(
            asked,
            json!({ "sessionId": "h-1", "configOptions": options }),
        );
        self.answer(conn, req).unwrap().unwrap()
    }

    /// One turn of the session: prompted (`answer` in the `_meta` of the harness's answer), run
    /// (`during` in its running update's `_meta`) and ended.
    pub(crate) fn turn(
        &mut self,
        conn: ConnId,
        session: &Value,
        during: Option<Value>,
        answer: Option<Value>,
    ) {
        let prompt =
            json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "say one" }] });
        self.request(conn, "session/prompt", prompt);
        let asked = self.take("session/prompt");
        let mut answered = json!({ "messageId": format!("m-{}", self.now) });
        if let Some(meta) = answer {
            answered["_meta"] = meta;
        }
        self.harness_answers(asked, answered);
        let mut running = json!({ "sessionUpdate": "state_update", "state": "running" });
        if let Some(meta) = during {
            running["_meta"] = meta;
        }
        self.harness_says("h-1", &running);
        self.harness_says(
            "h-1",
            &json!({ "sessionUpdate": "state_update", "state": "idle" }),
        );
    }
}

//! The sessions' steps of a run: a client opens a session the daemon made (from now on, from
//! its start, its last turn), prompts one, and a harness speaks in one of its sessions. Which
//! session is the seed's pick among those made so far.

use localixd_contracts::frame::Inbound;
use localixd_core::Input;
use serde_json::{Value, json};

use super::Run;

impl Run {
    /// The daemon's ids of the sessions made so far, oldest first.
    fn made(&self) -> Vec<String> {
        let log = self.world.log();
        log.asked
            .iter()
            .filter(|(_, method)| *method == "session/new")
            .filter_map(|(key, _)| log.answers.get(key)?.first()?.as_ref().ok())
            .filter_map(|result| result["sessionId"].as_str().map(str::to_owned))
            .collect()
    }

    fn pick_made(&mut self) -> Option<String> {
        let made = self.made();
        let at = self.rng.below(made.len().max(1));
        made.get(at).cloned()
    }

    /// A client opens a session the daemon made, from the place the seed picks.
    pub(super) fn resume(&mut self, at: usize) {
        let Some(id) = self.pick_made() else { return };
        let mut params = json!({ "sessionId": id, "cwd": "/work", "mcpServers": [] });
        match self.rng.below(3) {
            0 => {}
            1 => params["replayFrom"] = json!({ "type": "start" }),
            _ => params["replayFrom"] = json!({ "type": "_ai.localix/tail", "turns": 1 }),
        }
        self.request(at, "session/resume", params);
    }

    /// A client prompts a session the daemon made.
    pub(super) fn prompt(&mut self, at: usize) {
        let Some(id) = self.pick_made() else { return };
        let prompt = json!([{ "type": "text", "text": "go" }]);
        self.request(
            at,
            "session/prompt",
            json!({ "sessionId": id, "prompt": prompt }),
        );
    }

    /// A running harness says something in one of its sessions: a chunk, a turn's state.
    pub(super) fn speak(&mut self) {
        let running: Vec<_> = self.world.running().iter().copied().collect();
        let Some(&conn) = running.get(self.rng.below(running.len().max(1))) else {
            return;
        };
        let sessions = self.world.agent().all();
        let Some(session) = sessions.get(self.rng.below(sessions.len().max(1))) else {
            return;
        };
        let theirs = session.id.clone();
        let update: Value = match self.rng.below(3) {
            0 => json!({ "sessionUpdate": "state_update", "state": "running" }),
            1 => json!({ "sessionUpdate": "state_update", "state": "idle" }),
            _ => json!({
                "sessionUpdate": "agent_message_chunk",
                "messageId": "m",
                "content": { "type": "text", "text": "word " },
            }),
        };
        let params = json!({ "sessionId": theirs, "update": update });
        let method = "session/update".to_owned();
        self.feed(Input::from_harness(
            conn,
            Inbound::Notification { method, params },
        ));
    }
}

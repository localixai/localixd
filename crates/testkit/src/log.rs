//! What a run's clients were asked and answered, and the invariants every run keeps.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::frame::ReqId;
use localixd_core::ConnId;
use serde_json::Value;

/// What clients were asked and answered, and what went wrong on the way.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Log {
    /// Each client request, by connection and number: its method.
    pub asked: BTreeMap<(ConnId, ReqId), String>,
    /// Each answer, by connection and number: the result, or the error's code.
    pub answers: BTreeMap<(ConnId, ReqId), Vec<Result<Value, i32>>>,
    /// Frames the core sent a connection that was not open at that moment.
    pub to_closed: Vec<(ConnId, String)>,
    /// Every input and effect, in order, as text: two runs of one seed have the same.
    pub trace: Vec<String>,
    /// The cursor of each `_ai.localix/sessions/changed` a connection heard, in order.
    pub list_cursors: BTreeMap<ConnId, Vec<String>>,
    /// Each time a harness was started while a process of it still ran (never, by the pool's
    /// rule: a new one waits for the one let go to end).
    pub doubled: Vec<String>,
}

impl Log {
    /// Holds a run to the invariants every run keeps; the first broken one, said.
    ///
    /// # Errors
    /// What is broken: a request answered twice, a request on a connection still open never
    /// answered, a frame to a closed connection, a session's id not the store's.
    pub fn check(&self, open: &BTreeSet<ConnId>) -> Result<(), String> {
        if let Some(doubled) = self.doubled.first() {
            return Err(doubled.clone());
        }
        if let Some((conn, frame)) = self.to_closed.first() {
            return Err(format!("{frame} sent to {conn:?}, which was not open"));
        }
        for (conn, cursors) in &self.list_cursors {
            let seqs: Vec<u64> = cursors
                .iter()
                .filter_map(|cursor| cursor.rsplit(':').next()?.parse().ok())
                .collect();
            if seqs.len() != cursors.len() || seqs.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(format!(
                    "{conn:?} heard the list's changes out of order: {cursors:?}"
                ));
            }
        }
        for (key, answers) in &self.answers {
            if answers.len() != 1 {
                return Err(format!("{key:?} answered {} times", answers.len()));
            }
        }
        for (key, method) in &self.asked {
            if open.contains(&key.0) && !self.answers.contains_key(key) {
                return Err(format!("{method} {key:?} never answered"));
            }
            let made = self.answers.get(key).and_then(|answers| answers.first());
            if method == "session/new"
                && let Some(Ok(result)) = made
                && !result["sessionId"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("s-"))
            {
                return Err(format!(
                    "{key:?}: a session not under the store's id: {result}"
                ));
            }
        }
        Ok(())
    }
}

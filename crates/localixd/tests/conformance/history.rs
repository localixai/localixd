//! The sessions' history cases (site/content/docs/protocol.md "`_ai.localix/session/history`"): a page asked
//! before a mark of no book the daemon keeps is answered `expired`, so the client opens the session
//! again.

use localixd_conformance::{Daemon, Outcome, ensure};
use serde_json::json;

/// `_ai.localix/session/history` of a session just made, before a mark of another run's book.
pub(crate) fn session_history_expired_mark(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    daemon.request(
        "initialize",
        &json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info }),
    )?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let id = made["result"]["sessionId"].clone();
    let page = json!({ "sessionId": id, "before": "AAAAAAAAAAAA.9.0", "turns": 5 });
    let answer = daemon.request("_ai.localix/session/history", &page)?;
    ensure(answer["result"]["expired"] == true, || {
        format!("not expired: {answer}")
    })
}

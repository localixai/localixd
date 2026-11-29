//! The daemon ends only once the store has answered every write it was asked (D5): a client of
//! `acp --embedded` closes its input as soon as its answer comes, and what the answer told it (a
//! session's id, a move, its first turn) must be on disk for the next daemon to find.

use serde_json::json;

use crate::rig::{CWD, Rig};

#[test]
fn the_daemon_ends_only_after_the_store_answered_what_it_was_asked() {
    let mut rig = Rig::new();
    let me = rig.client();
    rig.request(me, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    let made = rig.take("session/new");
    rig.store_held = Some(Vec::new());
    rig.answer(&made, json!({ "sessionId": "h-1", "configOptions": [] }));
    assert!(
        !rig.store_held.as_ref().unwrap().is_empty(),
        "the id map is asked"
    );
    rig.feed(localixd_core::Input::Shutdown);
    let harness = rig.harness.unwrap();
    rig.feed(localixd_core::Input::Harness(
        harness,
        localixd_core::HarnessEvent::Ended(localixd_core::Ended {
            code: Some(0),
            signal: None,
            stopped: true,
        }),
    ));
    assert!(!rig.exited, "a store write is still in flight");
    rig.release_store();
    assert!(rig.exited, "every write answered: the daemon may end");
    assert!(
        rig.records
            .values()
            .any(|record| record.harness_session == "h-1")
    );
}

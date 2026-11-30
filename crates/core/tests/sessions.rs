//! The sessions as a client sees them: a new session, every watcher's updates, a cursor, a
//! replay and the book, the tail and the history, held sessions, peers and places. The core in
//! process, the harness answered by the test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "sessions/exit.rs"]
mod exit;
#[path = "sessions/rig.rs"]
#[allow(
    dead_code,
    reason = "shared by two test targets, each using part of it"
)]
mod rig;
#[path = "sessions/seen.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod seen;
#[path = "sessions/updates.rs"]
#[allow(
    dead_code,
    reason = "shared by two test targets, each using part of it"
)]
mod updates;

use rig::{Got, Rig};
use serde_json::{Value, json};
use updates::{person, said, state, text};

/// A session opened by a second client from its cursor after the first client's updates.
fn resume(
    rig: &mut Rig,
    conn: localixd_core::ConnId,
    id: &str,
    from: Value,
) -> localixd_contracts::frame::ReqId {
    let mut params = json!({ "sessionId": id, "cwd": rig::CWD, "mcpServers": [] });
    if !from.is_null() {
        params["replayFrom"] = from;
    }
    rig.request(conn, "session/resume", params)
}

#[test]
fn a_new_session_answers_under_the_daemons_id_with_the_picker_first_and_is_listed_at_its_first_turn()
 {
    let mut rig = Rig::new();
    let me = rig.client();
    let req = rig.request(
        me,
        "session/new",
        json!({ "cwd": rig::CWD, "mcpServers": [] }),
    );
    let asked = rig.take("session/new");
    assert_eq!(asked.params, json!({ "cwd": rig::CWD, "mcpServers": [] }));
    let model = json!({ "configId": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "fast", "options": [{ "value": "fast", "name": "Fast" }] });
    let mode = json!({ "configId": "mode", "name": "Mode", "type": "select", "currentValue": "ask", "options": [] });
    rig.answer(
        &asked,
        json!({ "sessionId": "h-1", "configOptions": [model, &mode] }),
    );
    let got = rig.drain(me);
    let changed = |got: &[Got]| {
        got.iter()
            .filter_map(|got| {
                if let Got::Note("_ai.localix/sessions/changed", note) = got {
                    return Some(note["op"].clone());
                }
                None
            })
            .collect::<Vec<_>>()
    };
    // Made, the session is not listed: a harness keeps nothing of one never prompted.
    assert_eq!(changed(&got), Vec::<Value>::new(), "{got:?}");
    let answer = Rig::answer_to(&got, req).unwrap();
    assert_eq!(answer["sessionId"], "s-1");
    assert_eq!(
        answer["_meta"]["ai.localix/harness"],
        json!({ "id": "fake", "name": "Fake" })
    );
    let picker = &answer["configOptions"][0];
    assert_eq!(picker["currentValue"], "fake/fast");
    assert_eq!(
        picker["options"][0]["options"][0],
        json!({ "value": "fake/fast", "name": "Fast" })
    );
    assert_eq!(answer["configOptions"][1], mode);
    assert_eq!(rig.core.sessions().announcing(), 0);
    // Its first turn lists it, told `created` once.
    rig.update("h-1", &state("running"));
    assert_eq!(changed(&rig.drain(me)), vec![json!("created")]);
}

#[test]
fn every_watcher_gets_each_update_once_numbered_and_placed_and_a_late_one_joins_mid_turn() {
    let mut rig = Rig::new();
    let (one, two) = (rig.client(), rig.client());
    let id = rig.new_session(one, "h-1");
    rig.update("h-1", &state("running"));
    rig.update("h-1", &said("a1", "first"));
    // The second client opens it with no history: the running turn from its start, the picker
    // narrowed by that first turn (`moves.rs`) first, as the first watcher heard it.
    let req = resume(&mut rig, two, &id, Value::Null);
    let got = rig.drain(two);
    assert!(Rig::answer_to(&got, req).is_ok());
    let caught: Vec<String> = Rig::updates(&got).iter().map(text).collect();
    assert_eq!(caught, ["", "", "first"]);
    assert_eq!(
        Rig::updates(&got)[0]["update"]["sessionUpdate"],
        "config_option_update"
    );
    rig.update("h-1", &said("a2", "second"));
    let (mine, theirs) = (Rig::updates(&rig.drain(one)), Rig::updates(&rig.drain(two)));
    assert_eq!(mine.last(), theirs.last());
    let last = mine.last().unwrap();
    assert!(
        last["_meta"]["ai.localix/cursor"]
            .as_str()
            .unwrap()
            .ends_with(":4")
    );
    assert_eq!(last["_meta"]["ai.localix/at"], 1_700_000_000_000_u64);
    assert_eq!(
        last["update"]["_meta"]["ai.localix/place"],
        json!({ "turn": "1", "answer": "2" })
    );
    assert_eq!(
        rig.core
            .sessions()
            .watchers(&localixd_contracts::ids::SessionId::new(id))
            .len(),
        2
    );
}

#[test]
fn a_cursor_resumes_after_itself_and_one_of_another_run_is_told_restart_then_replayed() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    rig.update("h-1", &said("a1", "one"));
    rig.update("h-1", &said("a2", "two"));
    let cursor = Rig::updates(&rig.drain(one))[0]["_meta"]["ai.localix/cursor"].clone();
    rig.close(one);
    let back = rig.client();
    let req = resume(
        &mut rig,
        back,
        &id,
        json!({ "type": "_ai.localix/after", "cursor": cursor }),
    );
    let got = rig.drain(back);
    assert!(Rig::answer_to(&got, req).is_ok());
    let updates = Rig::updates(&got);
    assert_eq!(updates.iter().map(text).collect::<Vec<_>>(), ["two", ""]);
    assert_eq!(updates[1]["update"]["sessionUpdate"], "replay_complete");
    assert!(
        updates[1]["_meta"]["ai.localix/cursor"]
            .as_str()
            .unwrap()
            .ends_with(":2")
    );
    assert!(
        !rig.was_asked("session/resume"),
        "the harness is asked nothing"
    );
    // Another run's cursor: told so, then the history, from the book (a session made here, whole).
    let other = rig.client();
    let stale = json!({ "type": "_ai.localix/after", "cursor": "AAAAAAAAAAAA:1" });
    resume(&mut rig, other, &id, stale);
    let got = rig.drain(other);
    assert!(
        matches!(&got[0], Got::Note("_ai.localix/session/gap", gap) if gap["reason"] == "restart")
    );
    assert!(
        rig.was_asked("session/resume"),
        "an idle session not followed is replayed"
    );
}

#[test]
fn a_replay_goes_to_the_client_that_asked_alone_and_becomes_the_book_for_a_tail_and_its_pages() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    let two = rig.client();
    let req = resume(
        &mut rig,
        two,
        &id,
        json!({ "type": "_ai.localix/tail", "turns": 1 }),
    );
    let asked = rig.take("session/resume");
    assert_eq!(asked.params["replayFrom"], json!({ "type": "start" }));
    for turn in 0..3 {
        rig.update("h-1", &person(&format!("u{turn}"), &format!("ask {turn}")));
        rig.update("h-1", &said(&format!("a{turn}"), &format!("answer {turn}")));
    }
    rig.update("h-1", &json!({ "sessionUpdate": "replay_complete" }));
    // The first watcher hears the picker narrowed by the resume (`moves.rs`), nothing else.
    let heard = Rig::updates(&rig.drain(one));
    assert!(
        heard
            .iter()
            .all(|note| note["update"]["sessionUpdate"] == "config_option_update"),
        "nothing of a replay reaches the other watchers: {heard:?}"
    );
    rig.answer(&asked, json!({ "configOptions": [] }));
    let got = rig.drain(two);
    assert!(Rig::answer_to(&got, req).is_ok());
    let updates = Rig::updates(&got);
    assert_eq!(
        updates.iter().map(text).collect::<Vec<_>>(),
        ["ask 2", "answer 2", ""]
    );
    let history = &updates[2]["_meta"]["ai.localix/history"];
    assert_eq!(history["complete"], true);
    let page = rig.request(
        two,
        "_ai.localix/session/history",
        json!({ "sessionId": id, "before": history["older"], "turns": 5 }),
    );
    let answer = Rig::answer_to(&rig.drain(two), page).unwrap();
    let texts: Vec<String> = answer["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| text(&json!({ "update": update })))
        .collect();
    assert_eq!(texts, ["ask 0", "answer 0", "ask 1", "answer 1"]);
    assert_eq!(
        answer,
        json!({ "updates": answer["updates"].clone(), "complete": true })
    );
    let gone = rig.request(
        two,
        "_ai.localix/session/history",
        json!({ "sessionId": id, "before": "AAAAAAAAAAAA.9.0" }),
    );
    let expired = Rig::answer_to(&rig.drain(two), gone).unwrap();
    assert_eq!(
        expired,
        json!({ "updates": [], "complete": false, "expired": true })
    );
}

#[test]
fn opened_mid_turn_the_history_comes_from_the_book_with_no_replay_of_the_harness() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    rig.update("h-1", &person("u1", "hello"));
    rig.update("h-1", &state("running"));
    rig.update("h-1", &said("a1", "working"));
    let two = rig.client();
    let req = resume(&mut rig, two, &id, json!({ "type": "start" }));
    assert!(!rig.was_asked("session/resume"));
    let got = rig.drain(two);
    assert!(Rig::answer_to(&got, req).is_ok());
    let kinds: Vec<Value> = Rig::updates(&got)
        .iter()
        .map(|note| note["update"]["sessionUpdate"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            "user_message",
            // The picker narrowed by its first turn (`moves.rs`), as the first watcher heard it.
            "config_option_update",
            "state_update",
            "agent_message",
            "replay_complete"
        ]
    );
}

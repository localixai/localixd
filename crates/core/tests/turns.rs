//! Turns as a client sees them: a prompt sent again with its key, text chunks merged into one
//! message, a question to every watcher, the last watcher closing an idle session, a cold open's
//! replay. The core in process, the harness answered by the test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test code: a broken expectation is the test's failure"
)]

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
use updates::{chunk, person, said, text};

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
fn a_prompt_sent_again_with_its_key_is_answered_as_the_first_and_its_message_said_once_keyed() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "hi" }], "idempotencyKey": "k-1" });
    let first = rig.request(one, "session/prompt", prompt.clone());
    let again = rig.request(one, "session/prompt", prompt.clone());
    let asked = rig.take("session/prompt");
    assert_eq!(asked.params["sessionId"], "h-1");
    assert!(!rig.was_asked("session/prompt"), "put once");
    rig.answer(&asked, json!({ "messageId": "m-1" }));
    let got = rig.drain(one);
    assert_eq!(
        Rig::answer_to(&got, first),
        Ok(json!({ "messageId": "m-1" }))
    );
    assert_eq!(
        Rig::answer_to(&got, again),
        Ok(json!({ "messageId": "m-1" }))
    );
    // The harness had not said it: the daemon does, keyed; what the harness says later is dropped.
    let echoes: Vec<Value> = Rig::updates(&got)
        .into_iter()
        .filter(|note| note["update"]["sessionUpdate"] == "user_message")
        .collect();
    assert_eq!(echoes.len(), 1);
    assert_eq!(
        echoes[0]["update"]["_meta"]["ai.localix/prompt"],
        json!({ "idempotencyKey": "k-1" })
    );
    rig.update("h-1", &person("m-1", "hi"));
    assert_eq!(Rig::updates(&rig.drain(one)), Vec::<Value>::new());
    let later = rig.request(one, "session/prompt", prompt);
    assert_eq!(
        Rig::answer_to(&rig.drain(one), later),
        Ok(json!({ "messageId": "m-1" }))
    );
}

#[test]
fn text_chunks_of_one_message_go_as_one_after_the_merge_moment() {
    let mut rig = Rig::new();
    let one = rig.client();
    rig.new_session(one, "h-1");
    rig.update("h-1", &chunk("a", "Hel"));
    rig.update("h-1", &chunk("a", "lo"));
    assert_eq!(Rig::updates(&rig.drain(one)), Vec::<Value>::new());
    assert_eq!(
        rig.core
            .next_due()
            .map(localixd_contracts::time::Now::as_millis),
        Some(12)
    );
    rig.tick(12);
    let sent = Rig::updates(&rig.drain(one));
    assert_eq!(sent.iter().map(text).collect::<Vec<_>>(), ["Hello"]);
    assert_eq!(rig.core.next_due(), None, "no timer once nothing waits");
}

#[test]
fn a_question_goes_to_every_watcher_and_the_first_answer_wins_the_rest_withdrawn() {
    let mut rig = Rig::new();
    let (one, two) = (rig.client(), rig.client());
    let id = rig.new_session(one, "h-1");
    resume(&mut rig, two, &id, Value::Null);
    rig.drain(two);
    rig.harness_request(9, "session/request_permission", json!({ "sessionId": "h-1", "title": "Run ls?", "options": [{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }] }));
    let ask_of = |got: &[Got]| {
        got.iter()
            .find_map(|got| {
                if let Got::Ask(ask, _, params) = got {
                    return Some((*ask, params.clone()));
                }
                None
            })
            .unwrap()
    };
    let (first, params) = ask_of(&rig.drain(one));
    assert_eq!(params["sessionId"], id);
    let (second, _) = ask_of(&rig.drain(two));
    rig.answer_ask(
        one,
        first,
        json!({ "outcome": { "outcome": "selected", "optionId": "yes" } }),
    );
    assert_eq!(rig.drain(two).first(), Some(&Got::Withdraw(second)));
}

#[test]
fn the_last_watcher_closing_an_idle_session_closes_it_in_its_harness_unless_its_files_are_followed()
{
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    let req = rig.request(one, "session/close", json!({ "sessionId": id }));
    let asked = rig.take("session/close");
    assert_eq!(asked.params, json!({ "sessionId": "h-1" }));
    rig.answer(&asked, json!({}));
    assert_eq!(Rig::answer_to(&rig.drain(one), req), Ok(json!({})));
    assert!(rig.core.sessions().is_empty());
    // Closed, it is unknown to that client until it resumes it.
    let prompt = rig.request(
        one,
        "session/prompt",
        json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "x" }] }),
    );
    let refused = Rig::answer_to(&rig.drain(one), prompt);
    assert!(
        refused.is_err() && refused != Err(rig::NO_ANSWER),
        "{refused:?}"
    );
}

#[test]
fn a_cold_open_replays_to_the_client_and_history_trailing_the_replay_goes_to_it_alone() {
    let mut rig = Rig::new();
    let one = rig.client();
    let id = rig.new_session(one, "h-1");
    let req = rig.request(one, "session/close", json!({ "sessionId": id }));
    let asked = rig.take("session/close");
    rig.answer(&asked, json!({}));
    rig.drain(one);
    let _ = req;
    let (two, three) = (rig.client(), rig.client());
    resume(&mut rig, two, &id, json!({ "type": "start" }));
    let replay = rig.take("session/resume");
    rig.update("h-1", &person("u", "old"));
    rig.update("h-1", &json!({ "sessionUpdate": "replay_complete" }));
    rig.answer(&replay, json!({}));
    resume(&mut rig, three, &id, Value::Null);
    rig.drain(three);
    rig.update("h-1", &said("a", "late history"));
    let (mine, theirs) = (
        Rig::updates(&rig.drain(two)),
        Rig::updates(&rig.drain(three)),
    );
    assert_eq!(
        mine.iter().map(text).collect::<Vec<_>>(),
        ["old", "", "late history"]
    );
    assert!(theirs.is_empty(), "{theirs:?}");
}

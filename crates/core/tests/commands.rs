//! A harness's slash commands reach `session/options` before any session exists: learned from
//! what the harness offers (an `available_commands_update`, a `session/new` answer, a live
//! `session/options` answer), per folder with the harness's latest for a folder not seen yet,
//! and kept in its facts across a restart (D5). A live answer wins and is learned. The core in
//! process, the harness answered by the test.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "sessions/rig.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod rig;
#[path = "sessions/seen.rs"]
#[allow(
    dead_code,
    reason = "shared by several test targets, each using part of it"
)]
mod seen;

use localixd_core::ConnId;
use rig::{CWD, Rig};
use serde_json::{Value, json};

const OTHER: &str = "/elsewhere";

/// One command named `name`, as a harness offers it.
fn commands(name: &str) -> Value {
    json!([{ "type": "command", "name": name, "description": format!("Run {name}") }])
}

/// What `session/options` answers for a new session in `cwd` (or of the session `id`).
fn options(rig: &mut Rig, me: ConnId, cwd: &str, id: Option<&str>) -> Value {
    let mut ask = json!({ "cwd": cwd });
    if let Some(id) = id {
        ask["sessionId"] = id.into();
    }
    let req = rig.request(me, "session/options", ask);
    Rig::answer_to(&rig.drain(me), req).unwrap()
}

#[test]
fn commands_one_session_offered_are_answered_for_a_new_session_anywhere() {
    let mut rig = Rig::new();
    let me = rig.client();
    assert!(
        options(&mut rig, me, CWD, None)
            .get("availableCommands")
            .is_none()
    );
    rig.new_session(me, "h-1");
    let update = json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands("review") });
    rig.update("h-1", &update);
    rig.drain(me);
    let answer = options(&mut rig, me, CWD, None);
    assert_eq!(answer["availableCommands"], commands("review"));
    assert_eq!(answer["configOptions"][0]["configId"], "model");
    // A folder not seen yet: the harness's latest.
    let answer = options(&mut rig, me, OTHER, None);
    assert_eq!(answer["availableCommands"], commands("review"));
    assert!(!rig.was_asked("session/options"));
}

#[test]
fn each_folder_has_its_own_the_latest_stands_for_others_and_a_restart_keeps_them() {
    let mut rig = Rig::new();
    let me = rig.client();
    let id = rig.new_session(me, "h-1");
    let update = json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands("review") });
    rig.update("h-1", &update);
    // A session in another folder, its commands in the `session/new` answer.
    let made = rig.request(me, "session/new", json!({ "cwd": OTHER, "mcpServers": [] }));
    let asked = rig.take("session/new");
    let answer =
        json!({ "sessionId": "h-2", "configOptions": [], "availableCommands": commands("deploy") });
    rig.answer(&asked, answer);
    assert!(Rig::answer_to(&rig.drain(me), made).is_ok());
    let seen = |rig: &mut Rig, me, cwd, id| options(rig, me, cwd, id)["availableCommands"].clone();
    assert_eq!(seen(&mut rig, me, CWD, None), commands("review"));
    assert_eq!(seen(&mut rig, me, OTHER, None), commands("deploy"));
    assert_eq!(seen(&mut rig, me, "/third", None), commands("deploy"));
    // Another run: nothing live, the facts remember; a session not live answers its folder's.
    let mut rig = rig.restarted();
    let me = rig.client();
    assert_eq!(seen(&mut rig, me, CWD, None), commands("review"));
    assert_eq!(seen(&mut rig, me, "/third", None), commands("deploy"));
    assert_eq!(seen(&mut rig, me, CWD, Some(&id)), commands("review"));
    // Answered from the facts: the harness is not asked, only warmed once for the chat to come.
    assert!(
        !rig.was_asked("session/options"),
        "no harness was asked to answer"
    );
    assert_eq!(rig.spawned.len(), 1, "the harness warmed once");
}

#[test]
fn a_live_answer_wins_and_is_learned_for_the_folder() {
    let mut rig = Rig::new();
    rig.harness_caps = json!({ "session": { "options": {} } });
    let me = rig.client();
    rig.new_session(me, "h-1");
    let update = json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands("review") });
    rig.update("h-1", &update);
    rig.drain(me);
    let req = rig.request(me, "session/options", json!({ "cwd": CWD }));
    let asked = rig.take("session/options");
    let live = json!({ "configOptions": [], "availableCommands": commands("fresh") });
    rig.answer(&asked, live);
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["availableCommands"], commands("fresh"));
    // Asked again, the harness says none: what it said last is answered.
    let req = rig.request(me, "session/options", json!({ "cwd": CWD }));
    let asked = rig.take("session/options");
    rig.answer(&asked, json!({ "configOptions": [] }));
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["availableCommands"], commands("fresh"));
}

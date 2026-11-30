//! Each harness that can run here is learned before any session: a check of the machine starts
//! it and, when it advertises `session.options`, asks it once in the person's home what a new
//! session would offer, so every picker lists its models before it ever ran a session. Two are
//! learned at once; a process started only to learn is stopped as its learning ends, unless a
//! client warmed it meanwhile. A harness that cannot say is left to its first session and kept so
//! at its launch; one learned at its version is not asked again, this run or the next; a session
//! with no turn yet is told the picker filled in. The core in process, the harness answered by
//! the test.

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

use std::collections::BTreeMap;

use localixd_contracts::frame::Inbound;
use localixd_contracts::time::Now;
use localixd_core::{Boot, ConnId, Core, Effect, Ended, HarnessEvent, Input, ReadAnswer, ReadCall};
use rig::{CWD, Got, Rig};
use serde_json::{Value, json};

const HOME: &str = "/home/me";

/// A rig with `ids` that learns in [`HOME`], each harness advertising `session.options` when
/// `options` is set.
fn learning(ids: &[&str], options: bool) -> Rig {
    let mut rig = Rig::with_harnesses(ids);
    if options {
        rig.harness_caps = json!({ "session": { "options": {} } });
    }
    rig.core = Core::new(boot(&rig, Some(HOME)));
    rig
}

fn boot(rig: &Rig, learn_in: Option<&str>) -> Boot {
    Boot {
        version: "0.1.0".into(),
        harnesses: rig.harnesses.clone(),
        default_harness: rig.harnesses.first().map(|entry| entry.summary.id.clone()),
        harness_idle_ms: localixd_core::harnesses::IDLE_MS,
        seed: 7,
        wall_ms: 1_700_000_000_000,
        access: localixd_core::access::Settings::default(),
        facts: rig.facts.clone(),
        learn_in: learn_in.map(str::to_owned),
        limits: BTreeMap::new(),
        rules: BTreeMap::new(),
    }
}

/// The machine checked (the daemon's start, or a change heard): the check found the harnesses
/// the rig was booted with.
fn check(rig: &mut Rig, input: Input) {
    let effects: Vec<Effect> = rig.core.on(Now::from_millis(rig.now), input).collect();
    let read = effects.into_iter().find_map(|effect| {
        if let Effect::Read(ask, ReadCall::Harnesses { .. }) = effect {
            Some(ask)
        } else {
            None
        }
    });
    let found = ReadAnswer::Harnesses(Ok(rig.harnesses.clone()));
    rig.feed(Input::Read(read.unwrap(), found));
}

fn started(rig: &mut Rig) {
    check(rig, Input::Started { path: Vec::new() });
}

/// What a harness offers: a model select of `models`, and one command.
fn offered(models: &[&str]) -> Value {
    let values: Vec<Value> = (models.iter())
        .map(|model| json!({ "value": model, "name": model.to_uppercase() }))
        .collect();
    json!({
        "configOptions": [{ "type": "select", "configId": "model", "category": "model",
            "name": "Model", "currentValue": models[0], "options": values }],
        "availableCommands": [{ "name": "review", "description": "Review" }],
    })
}

/// The picker's groups a new chat in [`CWD`] is offered: each harness and its model values. A
/// harness that can say is asked for the folder and answers `live`.
fn groups(rig: &mut Rig, me: ConnId, live: &Value) -> Vec<(String, Vec<String>)> {
    let req = rig.request(me, "session/options", json!({ "cwd": CWD }));
    if rig.was_asked("session/options") {
        let asked = rig.take("session/options");
        rig.answer(&asked, live.clone());
    }
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    picked(&answer["configOptions"][0])
}

fn picked(picker: &Value) -> Vec<(String, Vec<String>)> {
    let groups = picker["options"].as_array().unwrap();
    (groups.iter())
        .map(|group| {
            let values = group["options"].as_array().unwrap();
            let values = values
                .iter()
                .map(|value| value["value"].as_str().unwrap().to_owned());
            (
                group["groupId"].as_str().unwrap().to_owned(),
                values.collect(),
            )
        })
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// How many requests of `method` the harness was sent and not answered.
fn asking(rig: &Rig, method: &str) -> usize {
    rig.asked
        .iter()
        .filter(|asked| asked.method == method)
        .count()
}

/// The process of `harness` ends, as one the daemon stopped does.
fn ended(rig: &mut Rig, harness: &str) {
    let conn = rig
        .spawned
        .iter()
        .find(|(_, name)| name.as_str() == harness);
    let conn = *conn.unwrap().0;
    let ended = Ended {
        code: Some(0),
        signal: None,
        stopped: true,
    };
    rig.feed(Input::Harness(conn, HarnessEvent::Ended(ended)));
}

#[test]
fn every_harness_is_asked_once_in_the_home_two_at_once_and_a_new_chat_offers_its_models() {
    let mut rig = learning(&["fake", "codex"], true);
    started(&mut rig);
    // Two at once, each in the home, making no session.
    assert_eq!(asking(&rig, "session/options"), 2);
    let first = rig.take("session/options");
    assert_eq!(first.params, json!({ "cwd": HOME }));
    let second = rig.take("session/options");
    rig.answer(&first, offered(&["m1", "m2"]));
    rig.answer(&second, offered(&["c1"]));
    assert!(!rig.was_asked("session/new"));
    assert_eq!(rig.spawned.len(), 2);
    assert_eq!(
        rig.stops, 2,
        "each process started only to learn is stopped"
    );
    ended(&mut rig, "fake");
    ended(&mut rig, "codex");
    let me = rig.client();
    assert_eq!(
        groups(&mut rig, me, &offered(&["m1", "m2"])),
        [
            ("fake".to_owned(), strings(&["fake/m1", "fake/m2"])),
            ("codex".to_owned(), strings(&["codex/c1"])),
        ]
    );
    // Learned at its version: a later check asks nothing, nor does the next run.
    let spawned = rig.spawned.len();
    started(&mut rig);
    assert!(!rig.was_asked("session/options"));
    assert_eq!(rig.spawned.len(), spawned, "nothing started to learn again");
    assert!(
        rig.facts
            .values()
            .all(|facts| facts.options_at.as_deref() == Some("0"))
    );
    let mut again = rig.restarted();
    again.harness_caps = json!({ "session": { "options": {} } });
    again.core = Core::new(boot(&again, Some(HOME)));
    started(&mut again);
    assert!(!again.was_asked("session/options"), "known from the facts");
    assert!(again.spawned.is_empty(), "nothing started to learn");
}

#[test]
fn a_third_harness_waits_for_one_of_the_two_learned_now() {
    let mut rig = learning(&["fake", "codex", "third"], true);
    started(&mut rig);
    assert_eq!(asking(&rig, "session/options"), 2);
    assert_eq!(rig.spawned.len(), 2, "the third not started yet");
    let first = rig.take("session/options");
    rig.answer(&first, offered(&["m1"]));
    assert_eq!(asking(&rig, "session/options"), 2, "the third asked now");
    assert_eq!(rig.spawned.len(), 3);
}

#[test]
fn a_harness_that_cannot_say_is_stopped_and_not_started_again_this_run_or_the_next() {
    let mut rig = learning(&["fake", "codex"], false);
    started(&mut rig);
    assert_eq!(rig.spawned.len(), 2, "each started once");
    assert_eq!(rig.stops, 2, "and stopped, having nothing to say");
    assert!(!rig.was_asked("session/options"));
    ended(&mut rig, "fake");
    ended(&mut rig, "codex");
    started(&mut rig);
    assert_eq!(rig.spawned.len(), 2, "not tried again at the same version");
    let kept = rig
        .facts
        .values()
        .filter_map(|facts| facts.no_options.as_ref());
    assert_eq!(kept.count(), 2, "kept at its launch in the facts");
    let mut again = rig.restarted();
    again.core = Core::new(boot(&again, Some(HOME)));
    started(&mut again);
    assert!(
        again.spawned.is_empty(),
        "the next run starts none to learn"
    );
    // Another command is another launch: learned again.
    let mut moved = again.restarted();
    moved.harnesses[1].launch.as_mut().unwrap().argv = vec!["codex2".into()];
    moved.core = Core::new(boot(&moved, Some(HOME)));
    started(&mut moved);
    assert_eq!(moved.spawned.values().collect::<Vec<_>>(), ["codex"]);
}

#[test]
fn a_process_a_client_warmed_meanwhile_stays_for_its_chat() {
    let mut rig = learning(&["fake", "codex"], true);
    started(&mut rig);
    let fake = rig.take("session/options");
    let codex = rig.take("session/options");
    // A client shows a new chat in the default harness while it is learned.
    let me = rig.client();
    let req = rig.request(me, "session/options", json!({ "cwd": CWD }));
    rig.answer(&fake, offered(&["m1"]));
    rig.answer(&codex, offered(&["c1"]));
    assert_eq!(rig.stops, 1, "only the one learning alone uses is stopped");
    let theirs = rig.take("session/options");
    rig.answer(&theirs, offered(&["m1"]));
    assert!(Rig::answer_to(&rig.drain(me), req).is_ok());
    assert_eq!(rig.stops, 1, "the warmed one waits for its chat");
}

#[test]
fn a_harness_that_refuses_is_tried_again_only_at_another_version() {
    let mut rig = learning(&["fake"], true);
    started(&mut rig);
    let asked = rig.take("session/options");
    rig.feed(Input::from_harness(
        asked.conn,
        Inbound::Answer {
            ask: asked.ask,
            result: Err(localixd_contracts::acp::Error::internal_error()),
        },
    ));
    assert_eq!(rig.stops, 1);
    ended(&mut rig, "fake");
    started(&mut rig);
    assert!(!rig.was_asked("session/options"));
    assert_eq!(rig.spawned.len(), 1);
}

#[test]
fn a_new_chat_with_no_turn_hears_its_picker_fill_in() {
    let mut rig = learning(&["fake", "codex"], true);
    let me = rig.client();
    rig.new_session(me, "h-1");
    rig.drain(me);
    started(&mut rig);
    // The session's own harness told its options as it made the session: only the other is asked.
    let asked = rig.take("session/options");
    rig.answer(&asked, offered(&["c1", "c2"]));
    assert!(!rig.was_asked("session/options"));
    let updates: Vec<Value> = (rig.drain(me).into_iter())
        .filter_map(|got| {
            if let Got::Note("session/update", params) = got
                && params["update"]["sessionUpdate"] == "config_option_update"
            {
                Some(params["update"]["configOptions"][0].clone())
            } else {
                None
            }
        })
        .collect();
    let last = updates.last().unwrap();
    assert_eq!(
        picked(last)[1],
        ("codex".to_owned(), strings(&["codex/c1", "codex/c2"]))
    );
    assert_eq!(
        rig.stops, 1,
        "the session's harness keeps running; codex is stopped"
    );
}

#[test]
fn harnesses_that_never_answer_are_stopped_at_their_deadline_and_the_next_is_learned() {
    let mut rig = learning(&["fake", "codex", "third"], true);
    started(&mut rig);
    let _silent = rig.take("session/options");
    let _silent_too = rig.take("session/options");
    rig.now = 119_999;
    rig.feed(Input::Due);
    assert_eq!(rig.stops, 0, "not before the deadline");
    rig.now = 120_000;
    rig.feed(Input::Due);
    assert_eq!(rig.stops, 2);
    let asked = rig.take("session/options");
    assert_eq!(
        rig.spawned.get(&asked.conn).map(String::as_str),
        Some("third")
    );
    // The stopped ones end, failing what was asked of them: nothing more happens.
    ended(&mut rig, "fake");
    ended(&mut rig, "codex");
    assert_eq!(rig.spawned.len(), 3);
}

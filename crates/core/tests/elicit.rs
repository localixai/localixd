//! A harness's forms and links (ACP v2 `elicitation/create`, `elicitation/complete`): put to the
//! session's watchers whose client takes the mode and whose device may answer, the first answer
//! the harness's; a link's completion told to the watchers that take links; a question tied to a
//! request, or of a mode the daemon does not take, `-32602`; one asked of a session the daemon
//! does not serve, or of a turn cancelled, answered `cancel`. The core in process, the harness
//! played by the test.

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

use localixd_contracts::frame::ReqId;
use localixd_core::ConnId;
use rig::{CWD, Got, Rig};
use serde_json::{Value, json};

/// The questions of `method` a client was put, each with its number and params.
fn asks(got: &[Got], method: &str) -> Vec<(localixd_contracts::frame::AskId, Value)> {
    got.iter()
        .filter_map(|got| {
            if let Got::Ask(ask, asked, params) = got
                && *asked == method
            {
                return Some((*ask, params.clone()));
            }
            None
        })
        .collect()
}

/// Three watchers of one session: one taking forms, one links, one neither.
fn watched() -> (Rig, [ConnId; 3]) {
    let mut rig = Rig::new();
    let forms = rig.client_taking(&json!({ "form": {} }));
    let links = rig.client_taking(&json!({ "url": {} }));
    let plain = rig.client();
    let id = rig.new_session(forms, "h-1");
    for conn in [links, plain] {
        rig.request(
            conn,
            "session/resume",
            json!({ "sessionId": id, "cwd": CWD, "mcpServers": [] }),
        );
    }
    for conn in [forms, links, plain] {
        rig.drain(conn);
    }
    (rig, [forms, links, plain])
}

fn form() -> Value {
    json!({ "sessionId": "h-1", "mode": "form", "message": "Your name?", "requestedSchema": { "type": "object", "properties": { "name": { "type": "string" } } } })
}

fn link() -> Value {
    json!({ "sessionId": "h-1", "mode": "url", "message": "Sign in", "elicitationId": "e-1", "url": "https://example.com/sign-in" })
}

#[test]
fn a_form_goes_to_the_watchers_that_take_forms_and_the_first_answer_is_the_harnesss() {
    let (mut rig, [forms, links, plain]) = watched();
    rig.harness_request(90, "elicitation/create", form());
    let put = asks(&rig.drain(forms), "elicitation/create");
    assert_eq!(put.len(), 1);
    assert_ne!(put[0].1["sessionId"], "h-1", "the daemon's own session id");
    assert_eq!(asks(&rig.drain(links), "elicitation/create").len(), 0);
    assert_eq!(asks(&rig.drain(plain), "elicitation/create").len(), 0);
    let answer = json!({ "action": "accept", "content": { "name": "Ada" } });
    rig.answer_ask(forms, put[0].0, answer.clone());
    assert_eq!(rig.harness_answers[&ReqId::new(90)], Ok(answer));
}

#[test]
fn a_link_goes_to_the_watchers_that_take_links_and_its_completion_follows_it() {
    let (mut rig, [forms, links, _]) = watched();
    rig.harness_request(91, "elicitation/create", link());
    assert_eq!(asks(&rig.drain(forms), "elicitation/create").len(), 0);
    let put = asks(&rig.drain(links), "elicitation/create");
    assert_eq!(put.len(), 1);
    rig.answer_ask(links, put[0].0, json!({ "action": "accept" }));
    rig.harness_notify("elicitation/complete", json!({ "elicitationId": "e-1" }));
    let told = rig.drain(links);
    assert!(
        told.contains(&Got::Note(
            "elicitation/complete",
            json!({ "elicitationId": "e-1" })
        )),
        "{told:?}"
    );
    let completes = |got: &[Got]| {
        got.iter()
            .filter(|got| matches!(got, Got::Note("elicitation/complete", _)))
            .count()
    };
    assert_eq!(completes(&rig.drain(forms)), 0);
    // Told once: a second completion of the same link reaches nobody.
    rig.harness_notify("elicitation/complete", json!({ "elicitationId": "e-1" }));
    assert_eq!(completes(&rig.drain(links)), 0);
}

#[test]
fn a_question_tied_to_a_request_or_of_another_mode_is_refused() {
    let (mut rig, _) = watched();
    let scoped = json!({ "requestId": 3, "mode": "form", "message": "?", "requestedSchema": { "type": "object", "properties": {} } });
    rig.harness_request(92, "elicitation/create", scoped);
    assert_eq!(rig.harness_answers[&ReqId::new(92)], Err(-32602));
    let other = json!({ "sessionId": "h-1", "mode": "_voice", "message": "?" });
    rig.harness_request(93, "elicitation/create", other);
    assert_eq!(rig.harness_answers[&ReqId::new(93)], Err(-32602));
}

#[test]
fn a_question_of_no_session_or_of_a_cancelled_turn_is_answered_cancel() {
    let (mut rig, [forms, ..]) = watched();
    let mut stray = form();
    stray["sessionId"] = "h-404".into();
    rig.harness_request(94, "elicitation/create", stray);
    assert_eq!(
        rig.harness_answers[&ReqId::new(94)],
        Ok(json!({ "action": "cancel" }))
    );
    rig.drain(forms);
    rig.harness_request(95, "elicitation/create", form());
    let put = asks(&rig.drain(forms), "elicitation/create");
    let session = put[0].1["sessionId"].clone();
    rig.feed(localixd_core::Input::from_client(
        forms,
        localixd_contracts::frame::Inbound::Notification {
            method: "session/cancel".into(),
            params: json!({ "sessionId": session }),
        },
    ));
    assert_eq!(
        rig.harness_answers[&ReqId::new(95)],
        Ok(json!({ "action": "cancel" }))
    );
}

//! A session opened again by a daemon started anew on the same folder (a client of
//! `localixd acp --embedded` starts one per command). A session that never had a turn holds
//! nothing in its harness, which keeps a session only once it has a message: when the harness no
//! longer finds it, it is made anew there, in the same folder, with the options it had set again
//! where the new session still offers them, the id map rebound, and the client answered as by any
//! resume (D5). A session that had a turn and is not found stays the harness's error.

use crate::rig::{CWD, Rig};
use crate::{made_in_alpha, models, pick, prompt};
use serde_json::json;

/// A session made in `alpha`, moved to `beta` and given beta's model `wide`, before any turn:
/// beta's session is `b-1`.
fn moved_to_beta_wide(rig: &mut Rig) {
    let me = rig.client();
    made_in_alpha(rig, me);
    let req = pick(rig, me, "beta");
    let asked = rig.take("session/new");
    rig.answer(
        &asked,
        json!({ "sessionId": "b-1", "configOptions": [models("deep", &["deep", "wide"])] }),
    );
    let close = rig.take("session/close");
    rig.answer(&close, json!({}));
    assert!(Rig::answer_to(&rig.drain(me), req).is_ok());
    let req = pick(rig, me, "beta/wide");
    let set = rig.take("session/set_config_option");
    rig.answer(
        &set,
        json!({ "configOptions": [models("wide", &["deep", "wide"])] }),
    );
    assert!(Rig::answer_to(&rig.drain(me), req).is_ok());
}

#[test]
fn a_session_with_no_turn_its_harness_forgot_is_made_anew_there_with_its_model() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    moved_to_beta_wide(&mut rig);
    let mut rig = rig.restarted();
    let me = rig.client();
    let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
    let req = rig.request(me, "session/resume", params);
    let resume = rig.take("session/resume");
    assert_eq!(rig.spawned[&resume.conn], "beta");
    assert_eq!(resume.params["sessionId"], "b-1");
    rig.refuse(&resume, -32002, "Session not found: b-1");
    let made = rig.take("session/new");
    assert_eq!(rig.spawned[&made.conn], "beta");
    assert_eq!(made.params, json!({ "cwd": CWD, "mcpServers": [] }));
    rig.answer(
        &made,
        json!({ "sessionId": "b-2", "configOptions": [models("deep", &["deep", "wide"])] }),
    );
    let set = rig.take("session/set_config_option");
    assert_eq!(
        set.params,
        json!({ "sessionId": "b-2", "configId": "model", "type": "id", "value": "wide" })
    );
    rig.answer(
        &set,
        json!({ "configOptions": [models("wide", &["deep", "wide"])] }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).expect("answered as a resume");
    assert_eq!(answer["configOptions"][0]["currentValue"], "beta/wide");
    let record = &rig.records["s-1"];
    assert_eq!(
        (record.harness.as_str(), record.harness_session.as_str()),
        ("beta", "b-2")
    );
    // Its first turn runs in the session made anew.
    prompt(&mut rig, me);
    let put = rig.take("session/prompt");
    assert_eq!(put.params["sessionId"], "b-2");
}

#[test]
fn a_session_with_no_turn_its_harness_still_has_is_resumed_as_it_was() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    moved_to_beta_wide(&mut rig);
    let mut rig = rig.restarted();
    let me = rig.client();
    let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
    let req = rig.request(me, "session/resume", params);
    let resume = rig.take("session/resume");
    rig.answer(
        &resume,
        json!({ "configOptions": [models("wide", &["deep", "wide"])] }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(answer["configOptions"][0]["currentValue"], "beta/wide");
    assert!(!rig.was_asked("session/new"));
    assert_eq!(rig.records["s-1"].harness_session, "b-1");
}

#[test]
fn a_session_that_had_a_turn_and_is_not_found_stays_an_error() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    made_in_alpha(&mut rig, me);
    prompt(&mut rig, me);
    let put = rig.take("session/prompt");
    rig.answer(&put, json!({ "messageId": "m-1" }));
    let mut rig = rig.restarted();
    let me = rig.client();
    let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
    let req = rig.request(me, "session/resume", params);
    let resume = rig.take("session/resume");
    rig.refuse(&resume, -32002, "Session not found: a-1");
    assert_eq!(Rig::answer_to(&rig.drain(me), req), Err(-32002));
    assert!(!rig.was_asked("session/new"));
    assert_eq!(rig.records["s-1"].harness_session, "a-1");
}

#[test]
fn a_prompt_to_a_session_with_no_turn_after_its_harness_ended_runs_in_one_made_anew() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    moved_to_beta_wide(&mut rig);
    let beta = rig.harness.unwrap();
    rig.feed(localixd_core::Input::Harness(
        beta,
        localixd_core::HarnessEvent::Ended(localixd_core::Ended {
            code: Some(0),
            signal: None,
            stopped: false,
        }),
    ));
    let me = rig.client();
    crate::prompt_in(&mut rig, me, "s-1");
    let resume = rig.take("session/resume");
    rig.refuse(&resume, -32002, "Session not found: b-1");
    let made = rig.take("session/new");
    rig.answer(
        &made,
        json!({ "sessionId": "b-2", "configOptions": [models("deep", &["deep", "wide"])] }),
    );
    let set = rig.take("session/set_config_option");
    assert_eq!(set.params["value"], "wide", "the model the session had");
    rig.answer(
        &set,
        json!({ "configOptions": [models("wide", &["deep", "wide"])] }),
    );
    let put = rig.take("session/prompt");
    assert_eq!(put.params["sessionId"], "b-2");
}

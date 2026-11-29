//! A move that does not happen leaves everything as it was (ACP v2 session config options: a
//! refused set changes nothing): a harness that cannot open the session or refuses the chosen
//! model, whose new session is then ended, and a device that may configure the session but not
//! start one in the other harness (`-32003`, S1). The old session keeps its harness, options and
//! store record, no watcher hears a thing, and what waited for the move goes on in it.

use localixd_contracts::access::DeviceGrant;
use serde_json::json;

use crate::rig::{Got, Rig};
use crate::{learn_beta, made_in_alpha, models, pick, pick_in, prompt, prompt_in};

/// Nothing but the answer to the pick: no update, no list change.
fn only_answers(got: &[Got]) -> bool {
    got.iter().all(|got| matches!(got, Got::Answer(..)))
}

#[test]
fn a_harness_that_cannot_open_the_session_leaves_it_where_it_was_and_what_waited_goes_on() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    made_in_alpha(&mut rig, me);
    let req = pick(&mut rig, me, "beta");
    let asked = rig.take("session/new");
    // A prompt meanwhile waits for the move; another pick is refused until it ends.
    prompt(&mut rig, me);
    assert!(!rig.was_asked("session/prompt"));
    let again = pick(&mut rig, me, "alpha/fast");
    assert_eq!(Rig::answer_to(&rig.drain(me), again), Err(-32602));
    rig.refuse(&asked, -32603, "beta is not signed in");
    let got = rig.drain(me);
    assert_eq!(Rig::answer_to(&got, req), Err(-32603));
    assert!(!rig.was_asked("session/close"));
    let put = rig.take("session/prompt");
    assert_eq!(
        (rig.spawned[&put.conn].as_str(), &put.params["sessionId"]),
        ("alpha", &json!("a-1"))
    );
    assert_eq!(rig.records["s-1"].harness.as_str(), "alpha");
}

#[test]
fn a_model_the_new_harness_refuses_ends_its_session_and_changes_nothing() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let me = rig.client();
    learn_beta(&mut rig, me);
    let (before, _) = made_in_alpha(&mut rig, me);
    let req = pick_in(&mut rig, me, "s-2", "beta/wide");
    let asked = rig.take("session/new");
    rig.answer(
        &asked,
        json!({ "sessionId": "b-2", "configOptions": [models("deep", &["deep", "wide"])] }),
    );
    assert!(!rig.was_asked("session/close"), "the old one stays open");
    let set = rig.take("session/set_config_option");
    assert_eq!(set.params["sessionId"], "b-2");
    rig.refuse(&set, -32602, "no such model");
    let close = rig.take("session/close");
    assert_eq!(
        (rig.spawned[&close.conn].as_str(), close.params),
        ("beta", json!({ "sessionId": "b-2" }))
    );
    let got = rig.drain(me);
    assert_eq!(Rig::answer_to(&got, req), Err(-32602));
    assert!(only_answers(&got), "no watcher hears a thing: {got:?}");
    assert_eq!(rig.records["s-2"].harness.as_str(), "alpha");
    // Its options are as they were: asked again, the same picker; a prompt goes to alpha.
    let same = pick_in(&mut rig, me, "s-2", "alpha/fast");
    let set = rig.take("session/set_config_option");
    assert_eq!(set.params["sessionId"], "a-1");
    rig.answer(
        &set,
        json!({ "configOptions": [models("fast", &["fast"])] }),
    );
    let answer = Rig::answer_to(&rig.drain(me), same).unwrap();
    assert_eq!(answer["configOptions"], before["configOptions"]);
    prompt_in(&mut rig, me, "s-2");
    let put = rig.take("session/prompt");
    assert_eq!(rig.spawned[&put.conn], "alpha");
}

#[test]
fn a_device_that_may_not_start_a_session_in_the_other_harness_cannot_move_one_there() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let owner = rig.client();
    made_in_alpha(&mut rig, owner);
    // A device that may configure sessions but start none.
    let mut grant = serde_json::to_value(DeviceGrant::owner()).unwrap();
    grant["decisions"]["sessions.start"] = json!("deny");
    let me = rig.client_with(serde_json::from_value(grant).unwrap());
    let req = pick(&mut rig, me, "beta");
    let got = rig.drain(me);
    assert_eq!(Rig::answer_to(&got, req), Err(-32003));
    assert!(only_answers(&got), "{got:?}");
    assert!(!rig.was_asked("session/new") && !rig.was_asked("session/close"));
    assert!(rig.drain(owner).is_empty(), "no watcher hears a thing");
    assert_eq!(rig.records["s-1"].harness.as_str(), "alpha");
    // Configuring the session in its own harness it may.
    let own = pick(&mut rig, me, "alpha/fast");
    let set = rig.take("session/set_config_option");
    assert_eq!(rig.spawned[&set.conn], "alpha");
    rig.answer(
        &set,
        json!({ "configOptions": [models("fast", &["fast"])] }),
    );
    assert!(Rig::answer_to(&rig.drain(me), own).is_ok());
}

#[test]
fn the_picker_offers_a_device_only_the_harnesses_it_may_start_a_session_on() {
    let mut rig = Rig::with_harnesses(&["alpha", "beta"]);
    let owner = rig.client();
    let (answer, _) = made_in_alpha(&mut rig, owner);
    assert_eq!(crate::groups(&answer["configOptions"]), ["alpha", "beta"]);
    // A device narrowed to alpha: its own session's picker offers alpha alone, in the answer
    // and in every update it is sent after.
    let mut grant = serde_json::to_value(DeviceGrant::owner()).unwrap();
    grant["profile"] = json!("full");
    grant["harnesses"] = json!(["alpha"]);
    let me = rig.client_with(serde_json::from_value(grant).unwrap());
    let req = rig.request(
        me,
        "session/new",
        json!({ "cwd": crate::rig::CWD, "mcpServers": [] }),
    );
    let asked = rig.take("session/new");
    let options = json!([models("fast", &["fast"])]);
    rig.answer(
        &asked,
        json!({ "sessionId": "a-2", "configOptions": options }),
    );
    let answer = Rig::answer_to(&rig.drain(me), req).unwrap();
    assert_eq!(crate::groups(&answer["configOptions"]), ["alpha"]);
    let update = json!({ "sessionUpdate": "config_option_update", "configOptions": [models("fast", &["fast"])] });
    rig.update("a-2", &update);
    let told = crate::told_options(&rig.drain(me));
    assert_eq!(crate::groups(told.last().unwrap()), ["alpha"]);
    // A value it is not offered is refused by the gate, the harness never asked.
    let refused = pick_in(&mut rig, me, "s-2", "beta");
    assert_eq!(Rig::answer_to(&rig.drain(me), refused), Err(-32003));
    assert!(!rig.was_asked("session/new"));
}

//! A session reopened by daemons started anew, against a simple model (V1): over random model
//! choices, prompts and restarts whose harness has or has forgotten the session, a session with
//! no turn is always opened again with the model last chosen (made anew when forgotten), one that
//! had a turn and is forgotten is refused `-32002` with its record untouched, and the store's
//! `kept` is whether a prompt was ever taken. Seeded, so a failure repeats.

use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::json;

use crate::models;
use crate::rig::{CWD, Rig};

#[derive(Debug, Clone)]
enum Op {
    /// Choose `a1` or `a2`.
    Choose(bool),
    Prompt,
    /// A new daemon, a new client resuming; the harness has forgotten the session or not.
    Reopen {
        forgotten: bool,
    },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        2 => any::<bool>().prop_map(Op::Choose),
        1 => Just(Op::Prompt),
        2 => any::<bool>().prop_map(|forgotten| Op::Reopen { forgotten }),
    ]
}

/// The harness: how many sessions it made, and each one's model.
#[derive(Default)]
struct Alpha {
    made: u32,
    models: BTreeMap<String, String>,
}

/// Answers every request the harness was sent as `alpha` would, a new session's model `a1`;
/// `forgotten` refuses a resume as an agent that never kept the session.
fn answer_all(rig: &mut Rig, alpha: &mut Alpha, forgotten: bool) {
    while !rig.asked.is_empty() {
        let asked = rig.asked.remove(0);
        let options = |current: &str| json!([models(current, &["a1", "a2"])]);
        let theirs = asked.params["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let answer = match asked.method {
            "session/resume" if forgotten => {
                rig.refuse(&asked, -32002, "Resource not found");
                continue;
            }
            "session/new" => {
                alpha.made += 1;
                let theirs = format!("a-{}", alpha.made);
                alpha.models.insert(theirs.clone(), "a1".to_owned());
                json!({ "sessionId": theirs, "configOptions": options("a1") })
            }
            "session/set_config_option" => {
                let value = asked.params["value"].as_str().unwrap_or("a1").to_owned();
                alpha.models.insert(theirs, value.clone());
                json!({ "configOptions": options(&value) })
            }
            "session/resume" => {
                let current = alpha.models.get(&theirs).map_or("a1", String::as_str);
                json!({ "configOptions": options(current) })
            }
            "session/prompt" => json!({ "messageId": format!("m-{}", alpha.made) }),
            _ => json!({}),
        };
        rig.answer(&asked, answer);
    }
}

fn run(ops: &[Op]) {
    let mut rig = Rig::with_harnesses(&["alpha"]);
    let mut me = rig.client();
    let mut alpha = Alpha::default();
    rig.request(me, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    answer_all(&mut rig, &mut alpha, false);
    rig.drain(me);
    let (mut chosen, mut kept) = ("a1", false);
    for op in ops {
        match op {
            Op::Choose(second) => {
                let value = if *second { "a2" } else { "a1" };
                let params = json!({ "sessionId": "s-1", "configId": "model", "type": "id", "value": format!("alpha/{value}") });
                let req = rig.request(me, "session/set_config_option", params);
                answer_all(&mut rig, &mut alpha, false);
                let answer = Rig::answer_to(&rig.drain(me), req);
                // A choice of a session the harness let go waits for it to open, or fails.
                if answer.is_ok() {
                    chosen = value;
                }
            }
            Op::Prompt => {
                let params =
                    json!({ "sessionId": "s-1", "prompt": [{ "type": "text", "text": "hi" }] });
                let req = rig.request(me, "session/prompt", params);
                answer_all(&mut rig, &mut alpha, false);
                if Rig::answer_to(&rig.drain(me), req).is_ok() {
                    kept = true;
                }
            }
            Op::Reopen { forgotten } => {
                let before = rig.records["s-1"].clone();
                rig = rig.restarted();
                me = rig.client();
                let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
                let req = rig.request(me, "session/resume", params);
                answer_all(&mut rig, &mut alpha, *forgotten);
                let answer = Rig::answer_to(&rig.drain(me), req);
                if *forgotten && kept {
                    assert_eq!(answer, Err(-32002), "{ops:?}");
                    assert_eq!(rig.records["s-1"], before, "{ops:?}");
                    return;
                }
                let answer = answer.unwrap_or_else(|code| panic!("{code}: {ops:?}"));
                let current = &answer["configOptions"][0]["currentValue"];
                assert_eq!(current, &json!(format!("alpha/{chosen}")), "{ops:?}");
                let same = rig.records["s-1"].harness_session == before.harness_session;
                assert_eq!(same, !*forgotten, "made anew only when forgotten: {ops:?}");
            }
        }
        assert_eq!(rig.records["s-1"].kept, kept, "{ops:?}");
    }
}

proptest! {
    #![proptest_config(Config {
        cases: 128,
        rng_seed: RngSeed::Fixed(20_261_129),
        failure_persistence: None,
        ..Config::default()
    })]

    #[test]
    fn a_session_reopened_by_new_daemons_keeps_its_choice_and_is_refused_only_when_lost(
        ops in proptest::collection::vec(op(), 1..10),
    ) {
        run(&ops);
    }
}

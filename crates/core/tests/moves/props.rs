//! The picker against a simple model of it, over random picks, prompts and resumes of one session
//! in three harnesses (two with models, one without): the select never offers a value the daemon
//! refuses, a value it does not offer is refused, and the session's harness changes only before
//! its first turn (a resume changes nothing of that), to the one picked. A pick the harness refuses (opening the session
//! there, or setting the model) changes nothing: the harness, the store's record, the options told
//! and the old session stay as they were, and no watcher hears a thing. Seeded, so a failure
//! repeats (V1).

use std::collections::BTreeMap;

use localixd_core::ConnId;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Value, json};

use crate::rig::{CWD, Got, Rig};
use crate::{groups, models};

/// What the harnesses refuse while a pick is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refuse {
    Nothing,
    /// `session/new`: the harness moved to cannot open the session.
    Open,
    /// `session/set_config_option`: the harness refuses the model.
    Set,
}

#[derive(Debug, Clone)]
enum Op {
    /// The offered value at this index (modulo how many are offered), answered refusing this.
    Pick(usize, Refuse),
    /// A value no picker offers.
    Stray,
    Prompt,
    /// A second client resumes the session.
    Resume,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<usize>(), prop_oneof![
            2 => Just(Refuse::Nothing),
            1 => Just(Refuse::Open),
            1 => Just(Refuse::Set),
        ]).prop_map(|(at, refuse)| Op::Pick(at, refuse)),
        1 => Just(Op::Stray),
        1 => Just(Op::Prompt),
        1 => Just(Op::Resume),
    ]
}

/// What the test knows: the session's harness, whether it had a turn or a resume, and the
/// options each client was last told.
struct Model {
    harness: String,
    settled: bool,
    told: BTreeMap<ConnId, Value>,
}

/// The harnesses' models: `gamma` offers none.
fn models_of(harness: &str, current: Option<&str>) -> Value {
    let values: &[&str] = match harness {
        "alpha" => &["a1", "a2"],
        "beta" => &["b1", "b2"],
        _ => return json!([]),
    };
    json!([models(current.unwrap_or(values[0]), values)])
}

/// Every request the harnesses were sent, answered as each harness would but for `refuse`: whether
/// one was refused, and each session closed as `<harness>:<its session>`.
fn answer_all(rig: &mut Rig, made: &mut u32, refuse: Refuse) -> (bool, Vec<String>) {
    let (mut refused, mut closed) = (false, Vec::new());
    while !rig.asked.is_empty() {
        let asked = rig.asked.remove(0);
        let harness = rig.spawned[&asked.conn].clone();
        let refusing = match refuse {
            Refuse::Nothing => false,
            Refuse::Open => asked.method == "session/new",
            Refuse::Set => asked.method == "session/set_config_option",
        };
        if refusing {
            refused = true;
            rig.refuse(&asked, -32603, "refused");
            continue;
        }
        let answer = match asked.method {
            "session/new" => {
                *made += 1;
                json!({ "sessionId": format!("{harness}-{made}"), "configOptions": models_of(&harness, None) })
            }
            "session/set_config_option" => {
                json!({ "configOptions": models_of(&harness, asked.params["value"].as_str()) })
            }
            "session/prompt" => json!({ "messageId": format!("m-{made}") }),
            "session/close" => {
                closed.push(format!(
                    "{harness}:{}",
                    asked.params["sessionId"].as_str().unwrap()
                ));
                json!({})
            }
            _ => json!({}),
        };
        rig.answer(&asked, answer);
    }
    (refused, closed)
}

/// The options a client was last told, from its answers and `config_option_update`s.
fn take_told(rig: &mut Rig, model: &mut Model, conn: ConnId) -> Vec<Got> {
    let got = rig.drain(conn);
    for item in &got {
        let options = match item {
            Got::Answer(_, Ok(answer)) => answer.get("configOptions").cloned(),
            Got::Note("session/update", note)
                if note["update"]["sessionUpdate"] == "config_option_update" =>
            {
                note["update"].get("configOptions").cloned()
            }
            Got::Answer(..) | Got::Note(..) | Got::Ask(..) | Got::Withdraw(_) => None,
        };
        if let Some(options) = options {
            model.told.insert(conn, options);
        }
    }
    got
}

fn offered(options: &Value) -> Vec<String> {
    let groups = options[0]["options"].as_array().unwrap();
    let values = groups
        .iter()
        .flat_map(|group| group["options"].as_array().unwrap());
    values
        .map(|option| option["value"].as_str().unwrap().to_owned())
        .collect()
}

fn run(ops: &[Op]) {
    let mut rig = Rig::with_harnesses(&["alpha", "beta", "gamma"]);
    let (one, two) = (rig.client(), rig.client());
    let mut made = 0;
    let mut model = Model {
        harness: "alpha".to_owned(),
        settled: false,
        told: BTreeMap::new(),
    };
    rig.request(one, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
    answer_all(&mut rig, &mut made, Refuse::Nothing);
    take_told(&mut rig, &mut model, one);
    // The second client heard the list's news of the session; what it hears from now is checked.
    rig.drain(two);
    for op in ops {
        let options = model.told[&one].clone();
        let values = offered(&options);
        let record = rig.records["s-1"].clone();
        let mut refused_expected = false;
        let mut target = None;
        let mut refuse = Refuse::Nothing;
        let req = match op {
            Op::Pick(at, refusing) => {
                refuse = *refusing;
                let value = values[at % values.len()].clone();
                let harness = value.split('/').next().unwrap().to_owned();
                if harness != model.harness {
                    assert!(
                        !model.settled,
                        "another harness offered after a turn: {options}"
                    );
                }
                target = Some(harness);
                let params = json!({ "sessionId": "s-1", "configId": "model", "type": "id", "value": value });
                Some((one, rig.request(one, "session/set_config_option", params)))
            }
            Op::Stray => {
                refused_expected = true;
                let params = json!({ "sessionId": "s-1", "configId": "model", "type": "id", "value": "delta/x" });
                Some((one, rig.request(one, "session/set_config_option", params)))
            }
            Op::Prompt => {
                model.settled = true;
                let params =
                    json!({ "sessionId": "s-1", "prompt": [{ "type": "text", "text": "hi" }] });
                rig.request(one, "session/prompt", params);
                None
            }
            Op::Resume => {
                // Opening it again keeps it movable: its harness keeps nothing of it yet.
                let params = json!({ "sessionId": "s-1", "cwd": CWD, "mcpServers": [] });
                Some((two, rig.request(two, "session/resume", params)))
            }
        };
        let (refused, closed) = answer_all(&mut rig, &mut made, refuse);
        let got = take_told(&mut rig, &mut model, one);
        let got_two = take_told(&mut rig, &mut model, two);
        if refused {
            // Nothing changed: the asker gets the harness's error and nobody hears anything.
            let (conn, req) = req.unwrap();
            assert_eq!(conn, one);
            assert_eq!(Rig::answer_to(&got, req), Err(-32603), "{op:?}");
            let quiet = |got: &[Got]| got.iter().all(|got| matches!(got, Got::Answer(..)));
            assert!(
                quiet(&got) && quiet(&got_two),
                "{op:?}: {got:?} {got_two:?}"
            );
            assert_eq!(model.told[&one], options, "{op:?}");
            assert_eq!(rig.records["s-1"], record, "{op:?}");
            let old = format!("{}:{}", record.harness.as_str(), record.harness_session);
            assert!(!closed.contains(&old), "{op:?} closed the old session");
            assert_eq!(rig.records["s-1"].harness.as_str(), model.harness, "{op:?}");
            continue;
        }
        if let Some(target) = target {
            model.harness = target;
        }
        if let Some((conn, req)) = req {
            let got = if conn == one { &got } else { &got_two };
            let answer = Rig::answer_to(got, req);
            if refused_expected {
                assert_eq!(answer, Err(-32602));
            } else {
                assert!(
                    answer.is_ok(),
                    "{op:?} of {values:?} was answered {answer:?}"
                );
            }
        }
        assert_eq!(rig.records["s-1"].harness.as_str(), model.harness, "{op:?}");
        let told = &model.told[&one];
        if model.settled {
            assert_eq!(groups(told), [model.harness.clone()], "{op:?}");
        } else {
            assert_eq!(groups(told)[0], model.harness, "{op:?}");
            assert_eq!(groups(told).len(), 3, "{op:?}");
        }
    }
}

proptest! {
    #![proptest_config(Config {
        cases: 96,
        rng_seed: RngSeed::Fixed(20_261_129),
        failure_persistence: None,
        ..Config::default()
    })]

    #[test]
    fn the_picker_offers_only_what_the_daemon_takes_and_moves_only_before_a_turn(
        ops in proptest::collection::vec(op(), 1..12),
    ) {
        run(&ops);
    }
}

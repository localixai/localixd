//! What earlier runs learned of a harness reaches a client before that harness answers this run
//! (the model picker's options): the core is booted with the store's facts (`Boot::facts`), and a
//! session's model picker offers every other harness that can run here with the options it last
//! reported, though it never started this run.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken expectation is the test's failure"
)]

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::HarnessFacts;
use localixd_contracts::time::Now;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, FolderRead, HarnessEntry, Input, Launch, ReadAnswer,
    ReadCall, StoreAnswer, StoreCall,
};
use serde_json::{Value, json};

fn id(id: &str) -> HarnessId {
    HarnessId::try_from(id.to_owned()).unwrap()
}

fn entry(harness: &str, name: &str) -> HarnessEntry {
    let summary = HarnessSummary {
        id: id(harness),
        name: name.to_owned(),
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    let launch = Launch {
        argv: vec![harness.to_owned()],
        env: BTreeMap::new(),
    };
    HarnessEntry {
        summary,
        launch: Some(launch),
        sessions_dir: None,
        checked: localixd_core::Checked::default(),
    }
}

/// The models `beta` reported in an earlier run.
fn remembered() -> HarnessFacts {
    let models = json!([{
        "configId": "model", "name": "Model", "category": "model", "type": "select",
        "currentValue": "deep", "options": [{ "value": "deep", "name": "Deep" }],
    }]);
    HarnessFacts {
        options: Some(serde_json::from_value(models).unwrap()),
        ..HarnessFacts::default()
    }
}

/// Feeds `input`, every harness, store and read answered at once; what the client was answered.
fn run(core: &mut Core, input: Input, answers: &mut Vec<(ReqId, Result<Value, i32>)>) {
    let effects: Vec<Effect> = core.on(Now::from_millis(1), input).collect();
    for effect in effects {
        let next = match effect {
            Effect::Client(_, ToClient::Answer { req, result }) => {
                answers.push((req, result.map_err(|error| i32::from(error.code))));
                continue;
            }
            Effect::Harness(conn, ToHarness::Initialize { ask, .. }) => {
                let ready =
                    json!({ "protocolVersion": 2, "info": { "name": "alpha", "version": "0" } });
                Input::from_harness(
                    conn,
                    Inbound::Answer {
                        ask,
                        result: Ok(ready),
                    },
                )
            }
            Effect::Harness(conn, ToHarness::Request { ask, .. }) => {
                let made = json!({ "sessionId": "a-1", "configOptions": [] });
                Input::from_harness(
                    conn,
                    Inbound::Answer {
                        ask,
                        result: Ok(made),
                    },
                )
            }
            Effect::Store(ask, StoreCall::IdFor { .. }) => {
                Input::Store(ask, StoreAnswer::Id(SessionId::new("s-1".to_owned())))
            }
            Effect::Store(ask, _) => Input::Store(ask, StoreAnswer::Done),
            Effect::Read(ask, ReadCall::Folder(path)) => {
                Input::Read(ask, ReadAnswer::Folder(FolderRead::Real(path)))
            }
            // No session file on this machine.
            Effect::Read(ask, ReadCall::Print(_)) => Input::Read(ask, ReadAnswer::Print(None)),
            Effect::Client(..)
            | Effect::CloseClient(_)
            | Effect::Spawn(_)
            | Effect::Harness(..)
            | Effect::Stop(_)
            | Effect::Read(
                _,
                ReadCall::Files(_)
                | ReadCall::Machine
                | ReadCall::Harnesses { .. }
                | ReadCall::HarnessChange(_)
                | ReadCall::RegistryAgents
                | ReadCall::Ask(_),
            )
            | Effect::Git(..)
            | Effect::Watch(_)
            | Effect::Log(_)
            | Effect::Exit
            | Effect::Devices(..) => continue,
        };
        run(core, next, answers);
    }
}

#[test]
fn the_picker_offers_a_harness_by_what_an_earlier_run_learned() {
    let mut core = Core::new(Boot {
        version: "0.1.0".to_owned(),
        harnesses: vec![entry("alpha", "Alpha"), entry("beta", "Beta")],
        default_harness: Some(id("alpha")),
        harness_idle_ms: localixd_core::harnesses::IDLE_MS,
        seed: 1,
        wall_ms: 1_764_288_000_000,
        access: localixd_core::access::Settings::default(),
        facts: BTreeMap::from([(id("beta"), remembered())]),
        learn_in: None,
        limits: BTreeMap::new(),
        rules: BTreeMap::new(),
    });
    let conn = ConnId::new(1);
    let mut answers = Vec::new();
    run(
        &mut core,
        Input::Client(conn, ClientEvent::Opened(Box::new(DeviceGrant::owner()))),
        &mut answers,
    );
    let hello = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "t", "version": "0" } });
    let initialize = Inbound::Request {
        req: ReqId::new(1),
        method: "initialize".into(),
        params: hello,
    };
    run(
        &mut core,
        Input::from_client(conn, initialize),
        &mut answers,
    );
    let params = json!({ "cwd": "/work", "mcpServers": [] });
    let new = Inbound::Request {
        req: ReqId::new(2),
        method: "session/new".into(),
        params,
    };
    run(&mut core, Input::from_client(conn, new), &mut answers);
    let (_, made) = answers
        .iter()
        .find(|(req, _)| *req == ReqId::new(2))
        .unwrap();
    let picker = &made.as_ref().unwrap()["configOptions"][0];
    let beta = &picker["options"][1];
    assert_eq!(beta["groupId"], "beta", "{picker}");
    assert_eq!(
        beta["options"],
        json!([{ "value": "beta/deep", "name": "Deep" }]),
        "{picker}"
    );
}

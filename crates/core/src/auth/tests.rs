//! A sign-in call passed through: to the harness the client names, started for it, and its
//! answer back; the methods its `initialize` advertised in its detail; what it says of its
//! sign-in unasked told only to devices that may sign it in.

use std::collections::BTreeMap;

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{ReqId, ToClient, ToHarness};
use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

use super::{Auth, Call};
use crate::effect::Effect;
use crate::harnesses::{Checked, HarnessEntry, Launch, Pool};
use crate::machine::{self, Caller, Machine, Reply};
use crate::route::{Family, HarnessNote, Parsed};
use crate::{ConnId, HarnessConn, World};

fn entry(name: &str) -> HarnessEntry {
    HarnessEntry {
        summary: HarnessSummary {
            id: id(name),
            name: name.to_uppercase(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec![name.to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: None,
        checked: Checked {
            command: Some(format!("/usr/bin/{name}")),
            found: Some("1.0.0".to_owned()),
            ..Checked::default()
        },
    }
}

/// Two harnesses, `a` the default; client 1 may sign in, client 2 may not.
fn world() -> World {
    let pool = Pool::new(vec![entry("a"), entry("b")], Some(id("a")));
    let mut world = World::new("0".to_owned(), pool, 1, 0);
    let no_login = DeviceGrant {
        decisions: Decisions::all(Decision::Allow).with(Capability::AgentsLogin, Decision::Deny),
        ..DeviceGrant::owner()
    };
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world.peers.open(ConnId::new(2), no_login);
    for conn in [1, 2] {
        world
            .peers
            .initialized(ConnId::new(conn), crate::Speaks::Extension);
    }
    world
}

fn id(name: &str) -> HarnessId {
    HarnessId::try_from(name.to_owned()).unwrap()
}

fn call(auth: &mut Auth, world: &mut World, req: u64, method: &str, params: Value) {
    let Parsed::Mine(Ok(call)) = Call::parse(method, params) else {
        panic!("not a sign-in call: {method}");
    };
    let from = Caller {
        conn: ConnId::new(1),
        req: ReqId::new(req),
    };
    auth.call(world, from, call);
}

/// The harness started for a call answers `initialize` with `answer`; the frames it is then
/// sent, with the conn it runs on.
fn started(world: &mut World, answer: Value) -> (HarnessConn, Vec<ToHarness>) {
    let initialize = world.out.iter().find_map(|effect| {
        let Effect::Harness(conn, ToHarness::Initialize { ask, .. }) = effect else {
            return None;
        };
        Some((*conn, *ask))
    });
    let (conn, ask) = initialize.unwrap();
    world.asks.remove(&ask);
    world.out.clear();
    world.initialized(conn, Ok(answer));
    let sent = std::mem::take(&mut world.out)
        .into_iter()
        .filter_map(|effect| {
            let Effect::Harness(_, frame) = effect else {
                return None;
            };
            Some(frame)
        })
        .collect();
    (conn, sent)
}

/// What clients were sent: (conn, the method or `answer <req>`, params, result or error code).
fn told(world: &mut World) -> Vec<(ConnId, String, Value)> {
    std::mem::take(&mut world.out)
        .into_iter()
        .filter_map(|effect| {
            let Effect::Client(conn, frame) = effect else {
                return None;
            };
            if let ToClient::Notify { method, params } = frame {
                Some((conn, method.to_owned(), params))
            } else if let ToClient::Answer { req, result } = frame {
                let said = result.unwrap_or_else(|error| json!({ "code": i32::from(error.code) }));
                Some((conn, format!("answer {}", req.get()), said))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_call_goes_to_the_harness_named_and_its_answer_comes_back() {
    let mut world = world();
    let mut auth = Auth;
    let meta = json!({ "ai.localix/harness": { "id": "b" }, "traceparent": "t" });
    call(
        &mut auth,
        &mut world,
        7,
        "auth/status",
        json!({ "_meta": meta }),
    );
    let methods =
        json!([{ "methodId": "browser", "name": "Sign in with a browser", "type": "agent" }]);
    let (conn, sent) = started(&mut world, json!({ "authMethods": methods }));
    assert_eq!(world.pool().harness_of(conn), Some(&id("b")));
    let [
        ToHarness::Request {
            ask,
            method,
            params,
        },
    ] = sent.as_slice()
    else {
        panic!("not one request: {sent:?}");
    };
    assert_eq!(*method, "auth/status");
    assert_eq!(
        params["_meta"],
        json!({ "traceparent": "t" }),
        "only trace keys cross (D4)"
    );

    let machine::Waiting::Auth(waiting) = world.asks.remove(ask).unwrap().waiting else {
        panic!("not the sign-in family's wait");
    };
    let status = json!({ "state": "unauthenticated" });
    auth.answered(&mut world, waiting, Reply::Rpc(Ok(status.clone())));
    assert_eq!(
        told(&mut world),
        [(ConnId::new(1), "answer 7".to_owned(), status)]
    );

    let methods = world.pool().auth_methods(&id("b")).unwrap();
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].id, "browser");
    assert_eq!(world.pool().auth_methods(&id("a")), None);
}

#[test]
fn a_call_naming_no_harness_goes_to_the_default() {
    let mut world = world();
    let mut auth = Auth;
    call(
        &mut auth,
        &mut world,
        3,
        "auth/login",
        json!({ "methodId": "browser" }),
    );
    let (conn, sent) = started(&mut world, json!({}));
    assert_eq!(world.pool().harness_of(conn), Some(&id("a")));
    assert!(matches!(
        sent.as_slice(),
        [ToHarness::Request {
            method: "auth/login",
            ..
        }]
    ));
}

#[test]
fn a_status_update_reaches_only_devices_that_may_sign_the_harness_in() {
    let mut world = world();
    let mut auth = Auth;
    call(&mut auth, &mut world, 1, "auth/status", json!({}));
    let (conn, _) = started(&mut world, json!({}));
    drop(told(&mut world));
    let update = json!({ "state": "authenticated" });
    let Some(Ok(HarnessNote::Auth(note))) = HarnessNote::parse("auth/status_update", update) else {
        panic!("not read as the sign-in family's");
    };
    auth.harness_note(&mut world, conn, note);
    let heard = told(&mut world);
    assert_eq!(heard.len(), 1, "{heard:?}");
    let (to, method, params) = &heard[0];
    assert_eq!(
        (*to, method.as_str()),
        (ConnId::new(1), "auth/status_update")
    );
    assert_eq!(params["state"], "authenticated");
    assert_eq!(params["_meta"]["ai.localix/harness"], json!({ "id": "a" }));
}

#[test]
fn an_unknown_harness_is_refused() {
    let mut world = world();
    let mut auth = Auth;
    let meta = json!({ "ai.localix/harness": { "id": "nobody" } });
    call(
        &mut auth,
        &mut world,
        4,
        "providers/list",
        json!({ "_meta": meta }),
    );
    let heard = told(&mut world);
    assert_eq!(
        heard,
        [(
            ConnId::new(1),
            "answer 4".to_owned(),
            json!({ "code": -32602 })
        )]
    );
}

mod terminal;
mod tied;

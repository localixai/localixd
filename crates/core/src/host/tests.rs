//! `_ai.localix/harnesses/refresh`: one check of the machine at a time, the refreshes asked while
//! it runs sharing the next one; what changed told to every client before the callers are answered;
//! a harness gone is `missing`, one found speaking another ACP version stays so while it is started
//! the same way.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::acp::Error;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{LOWER_VERSION, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

use super::{Call, Host};
use crate::effect::Effect;
use crate::harnesses::{Checked, HarnessEntry, Launch, Pool};
use crate::io::{ReadAnswer, ReadCall};
use crate::machine::{self, Caller, Machine, Reply};
use crate::{ConnId, HarnessConn, World};

mod installs;
mod manage;
mod preparing;

fn entry(name: &str, state: HarnessStateKind, found: &str) -> HarnessEntry {
    HarnessEntry {
        summary: HarnessSummary {
            id: HarnessId::try_from(name.to_owned()).unwrap(),
            name: name.to_uppercase(),
            description: None,
            icon: None,
            state,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec![name.to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: None,
        checked: Checked {
            command: Some(format!("/usr/bin/{name}")),
            found: Some(found.to_owned()),
            ..Checked::default()
        },
    }
}

fn world(entries: Vec<HarnessEntry>) -> World {
    let mut world = World::new("0".to_owned(), Pool::new(entries, None), 1, 0);
    for conn in [1, 2] {
        world.peers.open(ConnId::new(conn), DeviceGrant::owner());
        world
            .peers
            .initialized(ConnId::new(conn), crate::Speaks::Extension);
    }
    world
}

fn refresh(host: &mut Host, world: &mut World, conn: u64, req: u64) {
    let from = Caller {
        conn: ConnId::new(conn),
        req: ReqId::new(req),
    };
    host.call(
        world,
        from,
        Call::HarnessesRefresh(serde_json::from_value(json!({})).unwrap()),
    );
    host.settle(world);
}

/// The checks of the machine asked since the last look, each with what it waits for.
fn checks(world: &mut World) -> Vec<machine::Waiting> {
    asked(world)
        .into_iter()
        .map(|(_, waiting)| waiting)
        .collect()
}

/// The checks asked since the last look, each with whether it reaches the network.
fn asked(world: &mut World) -> Vec<(bool, machine::Waiting)> {
    let effects = std::mem::take(&mut world.out);
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::Read(ask, ReadCall::Harnesses { network }) = effect else {
                return None;
            };
            Some((*network, world.asks.remove(ask)?.waiting))
        })
        .collect()
}

/// The check `waiting` ends with `found`; what clients were sent, in order.
fn found(
    host: &mut Host,
    world: &mut World,
    waiting: machine::Waiting,
    found: Vec<HarnessEntry>,
) -> Vec<(ConnId, String, Value)> {
    let machine::Waiting::Host(waiting) = waiting else {
        panic!("not the host's wait: {waiting:?}");
    };
    host.answered(
        world,
        waiting,
        Reply::Read(ReadAnswer::Harnesses(Ok(found))),
    );
    host.settle(world);
    sent(world)
}

/// What clients were sent since the last look: (conn, the method or `answer <req>`, params);
/// every other effect is left for the next look.
fn sent(world: &mut World) -> Vec<(ConnId, String, Value)> {
    let (sent, kept): (Vec<Effect>, Vec<Effect>) = std::mem::take(&mut world.out)
        .into_iter()
        .partition(|effect| matches!(effect, Effect::Client(..)));
    world.out = kept;
    sent.into_iter()
        .filter_map(|effect| {
            let Effect::Client(conn, frame) = effect else {
                return None;
            };
            if let ToClient::Notify { method, params } = frame {
                Some((conn, method.to_owned(), params))
            } else if let ToClient::Answer { req, result } = frame {
                Some((conn, format!("answer {}", req.get()), result.unwrap()))
            } else {
                None
            }
        })
        .collect()
}

/// `harness` is started and answers `initialize` in a version the daemon does not speak (the
/// shell's wire refuses it with `LOWER_VERSION`): it is `unsupported` from then on.
fn unsupported(world: &mut World, harness: &str) {
    let id = HarnessId::try_from(harness.to_owned()).unwrap();
    let waiting =
        machine::Waiting::Pool(crate::harnesses::Waiting::Initialize(HarnessConn::new(0)));
    drop(world.ask_harness(&id, "session/list", json!({}), waiting));
    let init = std::mem::take(&mut world.out)
        .into_iter()
        .find_map(|effect| {
            let Effect::Harness(conn, ToHarness::Initialize { ask, .. }) = effect else {
                return None;
            };
            Some((conn, ask))
        });
    let (conn, ask) = init.unwrap();
    world.asks.remove(&ask);
    world.initialized(conn, Err(Error::new(LOWER_VERSION, "v3 only")));
    world.failing.clear();
    world.out.clear();
    assert_eq!(
        world.pool().entry(&id).unwrap().summary.state,
        HarnessStateKind::Unsupported
    );
}

#[test]
fn refreshes_asked_while_a_check_runs_share_the_next_one() {
    let a = || entry("a", HarnessStateKind::Ready, "1.0.0");
    let mut world = world(vec![a()]);
    let mut host = Host::default();
    refresh(&mut host, &mut world, 1, 1);
    let first = checks(&mut world);
    assert_eq!(first.len(), 1);
    refresh(&mut host, &mut world, 1, 2);
    refresh(&mut host, &mut world, 2, 3);
    assert!(
        checks(&mut world).is_empty(),
        "a second check beside the first"
    );

    let told = found(
        &mut host,
        &mut world,
        first.into_iter().next().unwrap(),
        vec![a()],
    );
    let answered: Vec<&str> = told.iter().map(|(_, what, _)| what.as_str()).collect();
    assert_eq!(answered, ["answer 1"]);
    let next = checks(&mut world);
    assert_eq!(
        next.len(),
        1,
        "the refreshes asked meanwhile get one more check"
    );

    let told = found(
        &mut host,
        &mut world,
        next.into_iter().next().unwrap(),
        vec![a()],
    );
    let answered: Vec<(ConnId, &str)> = told.iter().map(|(c, w, _)| (*c, w.as_str())).collect();
    let (one, two) = (ConnId::new(1), ConnId::new(2));
    assert_eq!(answered, [(one, "answer 2"), (two, "answer 3")]);
    assert_eq!(checks(&mut world), [] as [machine::Waiting; 0]);
}

#[test]
fn what_changed_is_told_first_a_harness_gone_is_missing_and_unsupported_is_kept() {
    let mut world = world(vec![
        entry("a", HarnessStateKind::Ready, "1.0.0"),
        entry("b", HarnessStateKind::Ready, "1.0.0"),
        entry("c", HarnessStateKind::Ready, "1.0.0"),
    ]);
    unsupported(&mut world, "c");
    let mut host = Host::default();
    refresh(&mut host, &mut world, 1, 1);
    let check = checks(&mut world).into_iter().next().unwrap();
    let now = vec![
        entry("a", HarnessStateKind::Ready, "2.0.0"),
        entry("c", HarnessStateKind::Ready, "1.0.0"),
    ];
    let told = found(&mut host, &mut world, check, now);
    let order: Vec<(ConnId, &str)> = told.iter().map(|(c, w, _)| (*c, w.as_str())).collect();
    let (one, two) = (ConnId::new(1), ConnId::new(2));
    let changed = "_ai.localix/harnesses/changed";
    assert_eq!(order, [(one, changed), (two, changed), (one, "answer 1")]);
    let answer = &told[2].2;
    // `c` was unsupported and is again, started the same way: no change.
    assert_eq!(answer["changed"], json!(["a", "b"]));
    let states: Vec<&Value> = answer["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|harness| &harness["state"])
        .collect();
    assert_eq!(
        states,
        [&json!("ready"), &json!("missing"), &json!("unsupported")]
    );
    assert_eq!(answer["harnesses"][1]["command"], json!("b"));
}

#[test]
fn a_check_that_fails_fails_its_refreshes_and_changes_nothing() {
    let mut world = world(vec![entry("a", HarnessStateKind::Ready, "1.0.0")]);
    let mut host = Host::default();
    refresh(&mut host, &mut world, 1, 1);
    let Some(machine::Waiting::Host(check)) = checks(&mut world).into_iter().next() else {
        panic!("no check");
    };
    let why = "harnesses.toml: no such key".to_owned();
    host.answered(
        &mut world,
        check,
        Reply::Read(ReadAnswer::Harnesses(Err(why))),
    );
    let effects = std::mem::take(&mut world.out);
    let failed = effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::Client(_, ToClient::Answer { result: Err(_), .. })
        )
    });
    assert!(failed);
    assert_eq!(
        world.pool().entries()[0].summary.state,
        HarnessStateKind::Ready
    );
}

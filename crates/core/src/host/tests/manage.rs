//! A client's change of the harnesses: one thing at a time among the checks, the machine checked
//! again after a change made, its caller answered with that check's list; a change refused is
//! answered `-32602` at once; the registry's agents are read beside any check. A harness added by
//! its command is in `defined`.

use localixd_contracts::ext::harnesses::HarnessStateKind;
use localixd_contracts::frame::{ReqId, ToClient};
use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

use super::{asked, entry, found, refresh, sent, world};
use crate::effect::Effect;
use crate::host::{Call, Host};
use crate::io::{ChangeFailure, HarnessChange, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, Machine, Reply};
use crate::route::{Family, Parsed};
use crate::{ConnId, World};

mod defined;

fn caller(conn: u64, req: u64) -> Caller {
    Caller {
        conn: ConnId::new(conn),
        req: ReqId::new(req),
    }
}

fn call(host: &mut Host, world: &mut World, from: Caller, method: &str, params: Value) {
    let Parsed::Mine(Ok(call)) = Call::parse(method, params) else {
        panic!("not a host call: {method}");
    };
    host.call(world, from, call);
    host.settle(world);
}

/// The changes asked of the shell since the last look, each with what it waits for.
fn changes(world: &mut World) -> Vec<(HarnessChange, machine::Waiting)> {
    let (mine, kept): (Vec<Effect>, Vec<Effect>) = std::mem::take(&mut world.out)
        .into_iter()
        .partition(|effect| matches!(effect, Effect::Read(_, ReadCall::HarnessChange(_))));
    world.out = kept;
    mine.into_iter()
        .filter_map(|effect| {
            let Effect::Read(ask, ReadCall::HarnessChange(change)) = effect else {
                return None;
            };
            Some((change, world.asks.remove(&ask)?.waiting))
        })
        .collect()
}

fn made(host: &mut Host, world: &mut World, waiting: machine::Waiting, answer: ReadAnswer) {
    let machine::Waiting::Host(waiting) = waiting else {
        panic!("not the host's wait: {waiting:?}");
    };
    host.answered(world, waiting, Reply::Read(answer));
    host.settle(world);
}

fn id(name: &str) -> HarnessId {
    HarnessId::try_from(name.to_owned()).unwrap()
}

#[test]
fn an_added_harness_is_checked_then_its_caller_answered_with_the_list() {
    let mut world = world(vec![entry("a", HarnessStateKind::Ready, "1.0.0")]);
    let mut host = Host::default();
    call(
        &mut host,
        &mut world,
        caller(1, 7),
        "_ai.localix/harnesses/add",
        json!({"id": "b"}),
    );
    let mut asked_changes = changes(&mut world);
    assert_eq!(asked_changes.len(), 1);
    let (change, waiting) = asked_changes.remove(0);
    assert_eq!(
        change,
        HarnessChange::Add {
            id: id("b"),
            force: false
        }
    );
    assert!(asked(&mut world).is_empty(), "a check beside the change");

    made(
        &mut host,
        &mut world,
        waiting,
        ReadAnswer::HarnessChanged(Ok(vec!["note".to_owned()])),
    );
    let mut checks = asked(&mut world);
    assert_eq!(checks.len(), 1, "the machine is checked after the change");
    let (network, waiting) = checks.remove(0);
    assert!(!network, "the check after a change reads the machine alone");

    let both = vec![
        entry("a", HarnessStateKind::Ready, "1.0.0"),
        entry("b", HarnessStateKind::Ready, "2.0.0"),
    ];
    let told = found(&mut host, &mut world, waiting, both);
    let changed: Vec<&(ConnId, String, Value)> = told
        .iter()
        .filter(|(_, method, _)| method == "_ai.localix/harnesses/changed")
        .collect();
    assert_eq!(changed.len(), 2, "every client hears of it");
    let answer = told
        .iter()
        .find(|(_, method, _)| method == "answer 7")
        .unwrap();
    assert_eq!(answer.0, ConnId::new(1));
    assert_eq!(answer.2["changed"], json!(["b"]));
    assert_eq!(answer.2["notes"], json!(["note"]));
    assert_eq!(answer.2["harnesses"].as_array().unwrap().len(), 2);
    let last_told = told
        .iter()
        .rposition(|(_, method, _)| method.ends_with("/changed"))
        .unwrap();
    let answered = told
        .iter()
        .position(|(_, method, _)| method == "answer 7")
        .unwrap();
    assert!(
        last_told < answered,
        "clients are told before the caller is answered"
    );
}

#[test]
fn a_change_asked_while_a_check_runs_waits_for_it() {
    let mut world = world(vec![entry("a", HarnessStateKind::Ready, "1.0.0")]);
    let mut host = Host::default();
    refresh(&mut host, &mut world, 2, 1);
    let mut running = asked(&mut world);
    assert_eq!(running.len(), 1);
    call(
        &mut host,
        &mut world,
        caller(1, 2),
        "_ai.localix/harnesses/remove",
        json!({"id": "a"}),
    );
    assert!(
        changes(&mut world).is_empty(),
        "a change beside a running check"
    );

    let (_, waiting) = running.remove(0);
    drop(found(
        &mut host,
        &mut world,
        waiting,
        vec![entry("a", HarnessStateKind::Ready, "1.0.0")],
    ));
    let asked_changes = changes(&mut world);
    assert_eq!(
        asked_changes.len(),
        1,
        "the change starts once the check ended"
    );
    assert_eq!(asked_changes[0].0, HarnessChange::Remove { id: id("a") });
}

#[test]
fn a_refused_change_is_answered_at_once_and_checks_nothing() {
    let mut world = world(vec![]);
    let mut host = Host::default();
    call(
        &mut host,
        &mut world,
        caller(1, 3),
        "_ai.localix/harnesses/add",
        json!({"id": "x"}),
    );
    let (_, waiting) = changes(&mut world).remove(0);
    let refused = ReadAnswer::HarnessChanged(Err(ChangeFailure::Refused("not listed".to_owned())));
    let machine::Waiting::Host(waiting) = waiting else {
        panic!("not the host's wait");
    };
    host.answered(&mut world, waiting, Reply::Read(refused));
    host.settle(&mut world);
    let (answers, kept): (Vec<Effect>, Vec<Effect>) = std::mem::take(&mut world.out)
        .into_iter()
        .partition(|effect| matches!(effect, Effect::Client(..)));
    world.out = kept;
    assert!(
        asked(&mut world).is_empty(),
        "no check after a refused change"
    );
    let [Effect::Client(conn, ToClient::Answer { req, result })] = answers.as_slice() else {
        panic!("not one answer: {answers:?}");
    };
    assert_eq!((*conn, req.get()), (ConnId::new(1), 3));
    let code = result
        .as_ref()
        .map_or_else(|error| i32::from(error.code), |_| 0);
    assert_eq!(code, -32602);
}

#[test]
fn the_registrys_agents_are_read_beside_a_running_check() {
    let mut world = world(vec![]);
    let mut host = Host::default();
    refresh(&mut host, &mut world, 2, 1);
    drop(asked(&mut world));
    call(
        &mut host,
        &mut world,
        caller(1, 4),
        "_ai.localix/harnesses/available",
        json!({}),
    );
    let asks: Vec<_> = (world.out.iter())
        .filter_map(|effect| {
            let Effect::Read(ask, ReadCall::RegistryAgents) = effect else {
                return None;
            };
            Some(*ask)
        })
        .collect();
    assert_eq!(asks.len(), 1, "the registry read once, beside the check");
    let waiting = world.asks.remove(&asks[0]).unwrap().waiting;
    world.out.clear();
    made(
        &mut host,
        &mut world,
        waiting,
        ReadAnswer::RegistryAgents(Ok(vec![])),
    );
    let told = sent(&mut world);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].1, "answer 4");
    assert_eq!(told[0].2["agents"], json!([]));
}

#[test]
fn a_removed_harness_is_forgotten_but_one_gone_by_itself_stays_missing() {
    let mut world = world(vec![
        entry("a", HarnessStateKind::Ready, "1.0.0"),
        entry("b", HarnessStateKind::Ready, "1.0.0"),
    ]);
    let mut host = Host::default();
    call(
        &mut host,
        &mut world,
        caller(1, 9),
        "_ai.localix/harnesses/remove",
        json!({"id": "a"}),
    );
    let (_, waiting) = changes(&mut world).remove(0);
    made(
        &mut host,
        &mut world,
        waiting,
        ReadAnswer::HarnessChanged(Ok(vec![])),
    );
    let (_, waiting) = asked(&mut world).remove(0);
    // Neither is found any more: `a` was taken away, `b` went by itself.
    let told = found(&mut host, &mut world, waiting, vec![]);
    let answer = told
        .iter()
        .find(|(_, method, _)| method == "answer 9")
        .unwrap();
    let listed: Vec<(&str, &str)> = (answer.2["harnesses"].as_array().unwrap().iter())
        .map(|harness| {
            (
                harness["id"].as_str().unwrap(),
                harness["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(listed, [("b", "missing")]);
    let mut changed: Vec<&str> = (answer.2["changed"].as_array().unwrap().iter())
        .map(|id| id.as_str().unwrap())
        .collect();
    changed.sort_unstable();
    assert_eq!(changed, ["a", "b"]);
}

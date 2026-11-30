//! The pool case by case (one start however many ask, the idle stop) and against a model (V1):
//! under random asks, answers, crashes, refused starts, idle stops and the daemon's end, never two
//! processes of one harness run at once, and every request asked of a harness is settled exactly
//! once (answered, or failed when its process went).

use std::collections::BTreeMap;

use localixd_contracts::acp::Error;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, LOWER_VERSION, ToHarness};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use serde_json::{Value, json};

use super::{CRASH_COOLDOWN_MS, Checked, HarnessEntry, IDLE_MS, Launch, Pool};
use crate::effect::Effect;
use crate::{HarnessConn, World, machine};

mod model;
mod refresh;
mod warm;

fn id(name: &str) -> HarnessId {
    HarnessId::try_from(name.to_owned()).unwrap()
}

fn entry(name: &str, state: HarnessStateKind) -> HarnessEntry {
    HarnessEntry {
        summary: HarnessSummary {
            id: id(name),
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
            ..Checked::default()
        },
    }
}

/// A world of the fake harnesses `a` and `b`, ready.
fn world() -> World {
    let pool = Pool::new(
        vec![
            entry("a", HarnessStateKind::Ready),
            entry("b", HarnessStateKind::Ready),
        ],
        None,
    );
    World::new("0".to_owned(), pool, 1, 0)
}

/// What a request in the tests waits for: nothing a family reads (the tests settle it).
fn waiting() -> machine::Waiting {
    machine::Waiting::Pool(super::Waiting::Initialize(HarnessConn::new(0)))
}

fn ask(world: &mut World, harness: &str) -> Result<AskId, Error> {
    world.ask_harness(&id(harness), "session/list", json!({}), waiting())
}

/// The processes started, and the `initialize` each was asked, among the effects.
fn started(effects: &[Effect]) -> Vec<(HarnessConn, AskId)> {
    let spawned: Vec<HarnessConn> = effects
        .iter()
        .filter_map(|effect| {
            let Effect::Spawn(spawn) = effect else {
                return None;
            };
            Some(spawn.conn)
        })
        .collect();
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::Harness(conn, ToHarness::Initialize { ask, .. }) = effect else {
                return None;
            };
            spawned.contains(conn).then_some((*conn, *ask))
        })
        .collect()
}

/// Answers `initialize` as the core routes it.
fn initialize(world: &mut World, conn: HarnessConn, ask: AskId, result: Result<Value, Error>) {
    if world.asks.remove(&ask).is_some() {
        world.initialized(conn, result);
    }
}

fn at(world: &mut World, millis: u64) {
    world.now = Now::from_millis(millis);
}

#[test]
fn starts_a_harness_once_however_many_ask_at_the_same_moment() {
    let mut world = world();
    for _ in 0..3 {
        ask(&mut world, "a").unwrap();
    }
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    assert_eq!(started(&effects).len(), 1);
}

#[test]
fn refuses_a_harness_that_is_not_installed_naming_what_is_missing_and_how_to_install_it() {
    let missing = entry("a", HarnessStateKind::Missing);
    let mut hinted = entry("b", HarnessStateKind::Missing);
    hinted.checked.install = Some("localixd harness add b".to_owned());
    let pool = Pool::new(vec![missing, hinted], None);
    let mut world = World::new("0".to_owned(), pool, 1, 0);
    let error = ask(&mut world, "a").unwrap_err();
    assert_eq!(
        error.message,
        "Invalid params: A needs a, which is not installed"
    );
    assert_eq!(error.data, Some(json!({ "harness": "a", "missing": "a" })));
    let error = ask(&mut world, "b").unwrap_err();
    assert_eq!(
        error.message,
        "Invalid params: B needs b, which is not installed; localixd harness add b"
    );
    assert!(
        world
            .out
            .iter()
            .all(|effect| !matches!(effect, Effect::Spawn(_)))
    );
}

#[test]
fn stops_starting_a_harness_that_keeps_ending_until_its_cooldown_is_over() {
    let mut world = world();
    let mut starts = 0;
    for tries in 0..3 {
        at(&mut world, tries * 1_000);
        ask(&mut world, "a").unwrap();
        let effects: Vec<Effect> = std::mem::take(&mut world.out);
        for (conn, _) in started(&effects) {
            starts += 1;
            world.harness_ended(conn);
        }
    }
    assert_eq!(starts, 3);
    at(&mut world, 2_500);
    let refused = ask(&mut world, "a").unwrap_err();
    assert!(
        refused.message.contains("stopped 3 times in a minute"),
        "{}",
        refused.message
    );
    assert_eq!(
        refused.data,
        Some(json!({ "harness": "a", "retryInMs": 29_500 }))
    );
    at(&mut world, 2_000 + CRASH_COOLDOWN_MS);
    assert!(
        ask(&mut world, "a").is_ok(),
        "started again once the cooldown is over"
    );
}

#[test]
fn a_harness_that_ended_while_starting_fails_its_start_and_counts_once() {
    let mut world = world();
    let asked = ask(&mut world, "a").unwrap();
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, _) = started(&effects)[0];
    world.harness_ended(conn);
    let failed: Vec<(machine::Waiting, Error)> = std::mem::take(&mut world.failing);
    assert_eq!(
        failed.len(),
        2,
        "its initialize and the request that started it"
    );
    assert!(
        failed[1]
            .1
            .message
            .contains("A did not start; `localixd harness check a` says why")
    );
    assert!(!world.asks.contains_key(&asked));
    assert_eq!(world.pool.recent(&id("a"), world.now).len(), 1);
}

#[test]
fn answering_another_version_marks_it_unsupported_and_refuses_it_without_starting() {
    let mut world = world();
    ask(&mut world, "a").unwrap();
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, init) = started(&effects)[0];
    initialize(
        &mut world,
        conn,
        init,
        Err(Error::new(LOWER_VERSION, "v3 only")),
    );
    let failed: Vec<(machine::Waiting, Error)> = std::mem::take(&mut world.failing);
    assert_eq!(
        failed[0].1.message,
        "Invalid params: A speaks an ACP version localixd does not; it speaks v1 and v2"
    );
    assert_eq!(
        world.pool.entry(&id("a")).unwrap().summary.state,
        HarnessStateKind::Unsupported
    );
    assert!(
        world
            .events
            .contains(&machine::Event::Pool(super::Event::Unsupported(id("a"))))
    );
    world.harness_ended(conn);
    world.out.clear();
    let again = ask(&mut world, "a").unwrap_err();
    assert_eq!(i32::from(again.code), -32602);
    assert!(
        world
            .out
            .iter()
            .all(|effect| !matches!(effect, Effect::Spawn(_)))
    );
}

#[test]
fn nothing_starts_once_the_daemon_ends_and_a_start_under_way_is_stopped() {
    let mut world = world();
    ask(&mut world, "a").unwrap();
    world.out.clear();
    world.shut_down();
    assert!(
        world
            .out
            .iter()
            .any(|effect| matches!(effect, Effect::Stop(_)))
    );
    let refused = ask(&mut world, "b").unwrap_err();
    assert_eq!(refused.message, "Internal error: localixd is stopping");
}

#[test]
fn an_idle_harness_is_stopped_once_its_moment_comes_and_starts_again_when_asked() {
    let mut world = world();
    let asked = ask(&mut world, "a").unwrap();
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, init) = started(&effects)[0];
    initialize(&mut world, conn, init, Ok(json!({ "protocolVersion": 2 })));
    world.settle_idle(|_| false);
    assert_eq!(world.deadlines.next(), None, "a request in flight holds it");
    world.asks.remove(&asked);
    at(&mut world, 5);
    world.settle_idle(|_| true);
    assert_eq!(world.deadlines.next(), None, "a session holds it");
    at(&mut world, 10);
    world.settle_idle(|_| false);
    at(&mut world, 20);
    world.settle_idle(|_| false);
    assert_eq!(
        world.deadlines.next(),
        Some(Now::from_millis(10 + IDLE_MS)),
        "armed once, then"
    );
    at(&mut world, 10 + IDLE_MS);
    while let Some(machine::Due::Pool(super::Due::Idle(due))) = world.deadlines.take_due(world.now)
    {
        world.idle_due(due);
    }
    assert!(world.out.iter().any(|effect| *effect == Effect::Stop(conn)));
    assert_eq!(world.pool.running(&id("a")), None);
    world.out.clear();
    ask(&mut world, "a").unwrap();
    assert!(
        started(&world.out).is_empty(),
        "the new one waits for the old one's end"
    );
    world.harness_ended(conn);
    assert_eq!(started(&world.out).len(), 1, "and starts once it has ended");
}

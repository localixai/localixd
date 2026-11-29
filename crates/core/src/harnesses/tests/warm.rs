//! The warm start and the idle stop case by case, and the idle rule against a model (V1): a
//! harness warmed is started once however often it is warmed, its next request goes to that
//! process, a start that fails fails as any does, and a process is stopped exactly when it has
//! been ready, unasked and unheld for its idle time since the last hold or warm.

use localixd_contracts::acp::Error;
use localixd_contracts::ext::harnesses::HarnessStateKind;
use localixd_contracts::frame::ToHarness;
use localixd_contracts::time::Now;
use proptest::prelude::*;
use serde_json::json;

use super::super::{Event, Pool};
use super::{ask, at, entry, id, initialize, started};
use crate::effect::Effect;
use crate::{HarnessConn, World, machine};

/// The idle time of these tests' pools.
const IDLE: u64 = 1_000;

/// A world of the fake harnesses `a` (ready) and `gone` (missing), idle after [`IDLE`].
fn world() -> World {
    let entries = vec![
        entry("a", HarnessStateKind::Ready),
        entry("gone", HarnessStateKind::Missing),
    ];
    World::new("0".to_owned(), Pool::new(entries, None).idling(IDLE), 1, 0)
}

/// Fires every idle stop due now; the processes stopped.
fn fire(world: &mut World) -> Vec<HarnessConn> {
    let mut stopped = Vec::new();
    while let Some(due) = world.deadlines.take_due(world.now) {
        let machine::Due::Pool(super::super::Due::Idle(conn)) = due else {
            continue;
        };
        world.idle_due(conn);
    }
    for effect in std::mem::take(&mut world.out) {
        if let Effect::Stop(conn) = effect {
            stopped.push(conn);
        }
    }
    stopped
}

#[test]
fn a_harness_warmed_twice_starts_once_and_its_next_request_goes_to_that_process() {
    let mut world = world();
    world.warm(&id("a"));
    world.warm(&id("a"));
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let starts = started(&effects);
    assert_eq!(starts.len(), 1, "one start for two quick asks");
    let (conn, init) = starts[0];
    initialize(&mut world, conn, init, Ok(json!({ "protocolVersion": 2 })));
    world.out.clear();
    world.warm(&id("a"));
    assert!(
        started(&world.out).is_empty(),
        "a running harness is not started again"
    );
    ask(&mut world, "a").unwrap();
    assert!(started(&world.out).is_empty(), "nor by its request");
    let sent = world.out.iter().any(
        |effect| matches!(effect, Effect::Harness(to, ToHarness::Request { .. }) if *to == conn),
    );
    assert!(sent, "the request went to the warmed process");
}

#[test]
fn a_warm_start_that_fails_counts_as_a_failed_start_and_a_missing_harness_is_left_alone() {
    let mut world = world();
    world.warm(&id("a"));
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, init) = started(&effects)[0];
    initialize(&mut world, conn, init, Err(Error::internal_error()));
    assert!(
        world.failing.is_empty(),
        "nothing was asked of it but its start"
    );
    let not_started = machine::Event::Pool(Event::NotStarted(id("a")));
    assert!(world.events.contains(&not_started));
    assert_eq!(world.pool.recent(&id("a"), world.now).len(), 1);
    world.out.clear();
    world.warm(&id("gone"));
    let said = world
        .out
        .iter()
        .any(|effect| matches!(effect, Effect::Log(log) if log.event == "harness.not_warmed"));
    assert!(said, "said in the log");
    assert!(
        !world
            .out
            .iter()
            .any(|effect| matches!(effect, Effect::Spawn(_)))
    );
}

#[test]
fn a_warmed_harness_nobody_uses_is_stopped_its_idle_time_after_the_last_warm() {
    let mut world = world();
    world.warm(&id("a"));
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, init) = started(&effects)[0];
    initialize(&mut world, conn, init, Ok(json!({ "protocolVersion": 2 })));
    world.settle_idle(|_| false);
    assert_eq!(world.deadlines.next(), Some(Now::from_millis(IDLE)));
    at(&mut world, 400);
    world.warm(&id("a"));
    world.settle_idle(|_| false);
    assert_eq!(
        world.deadlines.next(),
        Some(Now::from_millis(400 + IDLE)),
        "warmed again"
    );
    at(&mut world, 399 + IDLE);
    assert!(fire(&mut world).is_empty(), "not before its moment");
    at(&mut world, 400 + IDLE);
    assert_eq!(fire(&mut world), [conn]);
    assert_eq!(world.pool.running(&id("a")), None);
}

/// What the idle model does next.
#[derive(Debug, Clone)]
enum Step {
    Warm,
    Ask,
    Answer,
    Hold(bool),
    Ready,
    Wait(u16),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => Just(Step::Warm),
        2 => Just(Step::Ask),
        2 => Just(Step::Answer),
        2 => any::<bool>().prop_map(Step::Hold),
        2 => Just(Step::Ready),
        4 => (0..1_500_u16).prop_map(Step::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x1d1e_57a7),
        cases: 512,
        ..ProptestConfig::default()
    })]

    /// The model: a process is free from the first settle that finds it ready, with no request
    /// in flight and no session holding it, and from a warm; it is stopped once it has been free
    /// for the idle time, and never otherwise.
    #[test]
    fn a_process_is_stopped_exactly_when_it_was_free_for_its_idle_time(
        steps in proptest::collection::vec(step(), 1..80)
    ) {
        let mut world = world();
        let (mut now, mut held, mut asks) = (0_u64, false, Vec::new());
        let mut init = None;
        let mut free_since: Option<u64> = None;
        for step in steps {
            match step {
                Step::Warm => {
                    world.warm(&id("a"));
                    free_since = None;
                }
                Step::Ask => {
                    if let Ok(asked) = ask(&mut world, "a") {
                        asks.push(asked);
                    }
                }
                Step::Answer => {
                    if let Some(asked) = asks.pop() {
                        world.asks.remove(&asked);
                    }
                }
                Step::Hold(holds) => held = holds,
                Step::Ready => {
                    if let Some((conn, ask)) = init.take() {
                        initialize(&mut world, conn, ask, Ok(json!({ "protocolVersion": 2 })));
                    }
                }
                Step::Wait(millis) => {
                    now += u64::from(millis);
                    at(&mut world, now);
                    let due = free_since.is_some_and(|since| since + IDLE <= now);
                    let running = world.pool.running(&id("a"));
                    let stopped = fire(&mut world);
                    prop_assert_eq!(!stopped.is_empty(), due, "at {} free since {:?}", now, free_since);
                    if let (true, Some(conn)) = (due, running) {
                        prop_assert_eq!(stopped, vec![conn]);
                        world.harness_ended(conn);
                        free_since = None;
                    }
                }
            }
            let effects: Vec<Effect> = std::mem::take(&mut world.out);
            if let Some(first) = started(&effects).first() {
                init = Some(*first);
            }
            asks.retain(|asked| world.asks.contains_key(asked));
            world.settle_idle(|_| held);
            let ready = world.pool.running(&id("a")).is_some() && init.is_none();
            if ready && asks.is_empty() && !held {
                free_since.get_or_insert(now);
            } else {
                free_since = None;
            }
        }
    }
}

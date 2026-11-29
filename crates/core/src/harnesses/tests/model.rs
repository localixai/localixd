//! The pool against a model of its processes (V1): under random asks, answers, `initialize`
//! answers (v2, another version, a failure), crashes, ends of processes let go, idle stops, the
//! clock, and at last the daemon's end, never two processes of one harness run at once, every
//! request asked of a harness is answered or failed, never both and never twice, and nothing is
//! left in flight once every process has ended.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, LOWER_VERSION};
use localixd_contracts::ids::HarnessId;
use proptest::prelude::*;
use serde_json::json;

use super::super::IDLE_MS;
use super::{at, id, initialize, started, world};
use crate::effect::Effect;
use crate::{HarnessConn, World, machine};

/// What the model does next.
#[derive(Debug, Clone)]
enum Step {
    Ask(bool),
    Answer(prop::sample::Index),
    Initialize(prop::sample::Index, u8),
    Crash(prop::sample::Index),
    End(prop::sample::Index),
    Idle(bool),
    Wait(u16),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => any::<bool>().prop_map(Step::Ask),
        3 => any::<prop::sample::Index>().prop_map(Step::Answer),
        2 => (any::<prop::sample::Index>(), 0..4_u8).prop_map(|(at, how)| Step::Initialize(at, how)),
        1 => any::<prop::sample::Index>().prop_map(Step::Crash),
        2 => any::<prop::sample::Index>().prop_map(Step::End),
        1 => any::<bool>().prop_map(Step::Idle),
        1 => (0..40_000_u16).prop_map(Step::Wait),
    ]
}

/// The first tag of the model's requests: what each waits for names it, so a failure says
/// which request it fails (a process's own `initialize` is numbered below it).
const TAG: u64 = 1_000_000;

/// The fake processes: which run, which were told to stop, and each request's fate.
#[derive(Default)]
struct Model {
    alive: BTreeMap<HarnessConn, HarnessId>,
    stopping: BTreeSet<HarnessConn>,
    inits: Vec<(HarnessConn, AskId)>,
    /// The requests in flight, by the pool's number, with their tag.
    asked: BTreeMap<AskId, u64>,
    next: u64,
    answered: BTreeSet<u64>,
    failed: BTreeMap<u64, u32>,
}

impl Model {
    fn ask(&mut self, world: &mut World, harness: &str) {
        let tag = TAG + self.next;
        self.next += 1;
        let waiting =
            machine::Waiting::Pool(super::super::Waiting::Initialize(HarnessConn::new(tag)));
        if let Ok(asked) = world.ask_harness(&id(harness), "session/list", json!({}), waiting) {
            self.asked.insert(asked, tag);
        }
    }

    fn answer(&mut self, world: &mut World, at: prop::sample::Index) {
        let Some(asked) = pick(self.asked.keys().copied(), at) else {
            return;
        };
        if let Some(tag) = self.asked.remove(&asked)
            && world.asks.remove(&asked).is_some()
        {
            self.answered.insert(tag);
        }
    }

    /// Takes the step's effects and failures, holding the pool to its rules.
    fn took(&mut self, world: &mut World) -> Result<(), TestCaseError> {
        let effects: Vec<Effect> = std::mem::take(&mut world.out);
        for effect in &effects {
            if let Effect::Spawn(spawn) = effect {
                let twice = self.alive.values().any(|alive| *alive == spawn.harness);
                prop_assert!(
                    !twice,
                    "two processes of {} at once",
                    spawn.harness.as_str()
                );
                self.alive.insert(spawn.conn, spawn.harness.clone());
            } else if let Effect::Stop(conn) = effect {
                self.stopping.insert(*conn);
            }
        }
        self.inits.extend(started(&effects));
        for (waiting, _) in world.failing.drain(..) {
            if let machine::Waiting::Pool(super::super::Waiting::Initialize(tag)) = waiting
                && tag.get() >= TAG
            {
                *self.failed.entry(tag.get()).or_default() += 1;
            }
        }
        self.asked.retain(|asked, _| world.asks.contains_key(asked));
        Ok(())
    }

    fn ended(&mut self, world: &mut World, conn: HarnessConn) {
        self.alive.remove(&conn);
        self.stopping.remove(&conn);
        world.harness_ended(conn);
    }
}

fn pick<T: Copy>(items: impl IntoIterator<Item = T>, at: prop::sample::Index) -> Option<T> {
    let items: Vec<T> = items.into_iter().collect();
    (!items.is_empty()).then(|| items[at.index(items.len())])
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x0dd_b00c),
        cases: 512,
        ..ProptestConfig::default()
    })]

    #[test]
    fn never_two_processes_of_a_harness_and_every_request_settles_once(
        steps in proptest::collection::vec(step(), 1..80)
    ) {
        let mut world = world();
        let mut model = Model::default();
        let mut now = 0_u64;
        for step in steps {
            match step {
                Step::Ask(first) => model.ask(&mut world, if first { "a" } else { "b" }),
                Step::Answer(at) => model.answer(&mut world, at),
                Step::Initialize(at, how) => {
                    if let Some(index) = pick(0..model.inits.len(), at) {
                        let (conn, init) = model.inits.remove(index);
                        let result = match how {
                            0 => Err(Error::new(LOWER_VERSION, "v1")),
                            1 => Err(Error::internal_error()),
                            _ => Ok(json!({ "protocolVersion": 2 })),
                        };
                        initialize(&mut world, conn, init, result);
                    }
                }
                Step::Crash(at) => {
                    if let Some(conn) = pick(model.alive.keys().copied(), at) {
                        model.ended(&mut world, conn);
                    }
                }
                Step::End(at) => {
                    if let Some(conn) = pick(model.stopping.iter().copied(), at) {
                        model.ended(&mut world, conn);
                    }
                }
                Step::Idle(held) => {
                    world.settle_idle(|_| held);
                    now += IDLE_MS;
                    at(&mut world, now);
                    while let Some(due) = world.deadlines.take_due(world.now) {
                        let machine::Due::Pool(super::super::Due::Idle(conn)) = due else { continue };
                        world.idle_due(conn);
                    }
                }
                Step::Wait(millis) => {
                    now += u64::from(millis);
                    at(&mut world, now);
                }
            }
            model.took(&mut world)?;
            world.settle_idle(|_| false);
        }
        world.shut_down();
        model.took(&mut world)?;
        while let Some(conn) = model.alive.keys().next().copied() {
            model.ended(&mut world, conn);
            model.took(&mut world)?;
        }
        prop_assert!(world.ended(), "the daemon ends once every process has");
        prop_assert!(model.asked.is_empty(), "requests still in flight: {:?}", model.asked);
        for tag in TAG..TAG + model.next {
            let failed = model.failed.get(&tag).copied().unwrap_or(0);
            let answered = model.answered.contains(&tag);
            // A request refused at once was never in flight: it is neither.
            prop_assert!(failed <= 1, "request {} failed {} times", tag, failed);
            prop_assert!(!(answered && failed == 1), "request {} answered and failed", tag);
        }
        prop_assert!(world.asks.is_empty(), "the pool still waits for {:?}", world.asks.keys());
    }
}

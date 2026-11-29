//! The board against a model (V1): any script of watches, unwatches, lists, refreshes, words
//! `alpha` says in the `_meta` of an update or of an answer, and a moving clock, by four devices
//! (the owner; one that may read `beta` alone; one that may read `alpha` alone; one without
//! `usage.read`), seeded so a failure repeats. What must hold, whatever the order:
//!
//! - every call is answered exactly once, at once (nothing is read, so nothing is waited on);
//! - a device is answered and told only the harnesses it may read;
//! - the board holds what the model says: each window as it was last said, `stale` once a reset
//!   has passed;
//! - each watcher that may read `alpha` is told once per change: once for a word that moved a
//!   window, once for each reset moment the clock passes while someone watches, never else.

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;
use localixd_core::ConnId;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Value, json};

use crate::rig::{Rig, WALL_MS, id, word};

const KINDS: [(&str, Option<&str>); 3] = [
    ("short", Some("five_hour")),
    ("long", Some("weekly")),
    ("other", None),
];
const USED: [f64; 6] = [0.0, 0.25, 0.5, 0.999, 1.2, -0.1];
const RESETS_AFTER_S: [u64; 3] = [10, 60, 300];

/// A client's call of usage.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Watch,
    Unwatch,
    List,
    Refresh,
}

impl Kind {
    const fn method(self) -> &'static str {
        match self {
            Self::Watch => "_ai.localix/usage/watch",
            Self::Unwatch => "_ai.localix/usage/unwatch",
            Self::List => "_ai.localix/usage/list",
            Self::Refresh => "_ai.localix/usage/refresh",
        }
    }
}

#[derive(Debug, Clone)]
enum Op {
    Call {
        at: usize,
        kind: Kind,
    },
    Say {
        kind: usize,
        used: usize,
        resets: Option<usize>,
        in_answer: bool,
    },
    Tick(u32),
}

fn op() -> impl Strategy<Value = Op> {
    let say = (
        0..3_usize,
        0..6_usize,
        proptest::option::of(0..3_usize),
        any::<bool>(),
    )
        .prop_map(|(kind, used, resets, in_answer)| Op::Say {
            kind,
            used,
            resets,
            in_answer,
        });
    let call = |weight: u32, kind: Kind| {
        (
            weight,
            (0..4_usize).prop_map(move |at| Op::Call { at, kind }),
        )
    };
    let (watch, unwatch, list, refresh) = (
        call(2, Kind::Watch),
        call(1, Kind::Unwatch),
        call(1, Kind::List),
        call(1, Kind::Refresh),
    );
    prop_oneof![
        watch.0 => watch.1,
        unwatch.0 => unwatch.1,
        list.0 => list.1,
        refresh.0 => refresh.1,
        4 => say,
        2 => (0..120_000_u32).prop_map(Op::Tick),
    ]
}

/// A device that may read `usage` of these harnesses (all when none).
fn device(name: &str, usage: bool, harnesses: Option<&[&str]>) -> DeviceGrant {
    let decision = if usage {
        Decision::Allow
    } else {
        Decision::Deny
    };
    DeviceGrant {
        device: DeviceId::try_from(name.to_owned()).unwrap(),
        name: name.to_owned(),
        decisions: Decisions::all(Decision::Allow).with(Capability::UsageRead, decision),
        folders: None,
        harnesses: harnesses.map(|list| list.iter().map(|each| id(each)).collect()),
    }
}

/// What each device may read of usage: `None` refused, else the harnesses, in the pool's order.
const SEES: [Option<&[&str]>; 4] = [
    Some(&["alpha", "beta"]),
    Some(&["beta"]),
    Some(&["alpha"]),
    None,
];

/// The model: each window `alpha` said, in the order first said, with its use and reset (ms).
#[derive(Default)]
struct Model {
    windows: Vec<(String, f64, Option<u64>)>,
    watchers: [bool; 4],
    told: [usize; 4],
}

impl Model {
    /// A word said; whether it moved a window.
    fn say(&mut self, kind: usize, used: usize, resets: Option<usize>) -> bool {
        let Some(window) = KINDS[kind].1 else {
            return false;
        };
        let percent = (USED[used] * 100.0).clamp(0.0, 100.0);
        let moment = resets.map(|at| (WALL_MS / 1_000 + RESETS_AFTER_S[at]) * 1_000);
        let said = (window.to_owned(), percent, moment);
        match self.windows.iter_mut().find(|(was, ..)| was == window) {
            Some(was) if *was == said => false,
            Some(was) => {
                *was = said;
                true
            }
            None => {
                self.windows.push(said);
                true
            }
        }
    }

    /// Every watcher that may read `alpha` is told `times` more.
    fn tell(&mut self, times: usize) {
        for device in 0..4 {
            if self.watchers[device] && SEES[device].is_some_and(|sees| sees.contains(&"alpha")) {
                self.told[device] += times;
            }
        }
    }

    /// The distinct reset moments in `(from, to]`, wall milliseconds.
    fn resets_between(&self, from: u64, to: u64) -> usize {
        let mut moments: Vec<u64> = self
            .windows
            .iter()
            .filter_map(|(_, _, at)| *at)
            .filter(|at| *at > from && *at <= to)
            .collect();
        moments.sort_unstable();
        moments.dedup();
        moments.len()
    }

    /// `alpha`'s windows as the board must list them at `wall`, and whether it is stale.
    fn alpha(&self, wall: u64) -> (Value, bool) {
        let windows = self
            .windows
            .iter()
            .map(|(id, used, at)| (id.clone(), *used, at.and_then(Timestamp::from_unix_millis)))
            .map(|(id, used, at)| json!({ "id": id, "used": used, "resetsAt": at }))
            .collect();
        let stale = self
            .windows
            .iter()
            .any(|(_, _, at)| at.is_some_and(|at| at <= wall));
        (Value::Array(windows), stale)
    }
}

/// `alpha`'s windows as listed, cut to what the model keeps.
fn windows(entry: &Value) -> Value {
    let cut = entry["windows"].as_array().unwrap().iter().map(|window| {
        json!({ "id": window["id"], "used": window["usedPercent"], "resetsAt": window["resetsAt"] })
    });
    Value::Array(cut.collect())
}

/// One client's call, answered once, at once, with what its device may see.
fn call(
    rig: &mut Rig,
    model: &mut Model,
    devices: &[ConnId],
    at: usize,
    kind: Kind,
) -> Result<(), TestCaseError> {
    let method = kind.method();
    let wall = WALL_MS + rig.now;
    let req = rig.request(devices[at], method, json!({}));
    let answer = rig.answer(devices[at], req);
    prop_assert!(
        rig.answer(devices[at], req).is_none(),
        "{} answered twice",
        method
    );
    let refused = SEES[at].is_none() && !matches!(kind, Kind::Unwatch);
    if refused {
        prop_assert_eq!(answer, Some(Err(-32003)), "{} not refused", method);
        return Ok(());
    }
    let Some(Ok(answer)) = answer else {
        return Err(TestCaseError::fail(format!(
            "{method} not answered: {answer:?}"
        )));
    };
    match kind {
        Kind::Watch => model.watchers[at] = true,
        Kind::Unwatch => model.watchers[at] = false,
        Kind::List | Kind::Refresh => {
            let usage = answer["usage"].as_array().cloned().unwrap_or_default();
            let shown: Vec<&str> = usage
                .iter()
                .filter_map(|entry| entry["harness"].as_str())
                .collect();
            prop_assert_eq!(Some(shown.as_slice()), SEES[at], "what it sees");
            if let Some(alpha) = usage.iter().find(|entry| entry["harness"] == "alpha") {
                let (expected, stale) = model.alpha(wall);
                prop_assert_eq!(windows(alpha), expected);
                prop_assert_eq!(&alpha["stale"], &json!(stale));
            }
        }
    }
    Ok(())
}

fn check(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut rig = Rig::new();
    let devices: Vec<ConnId> = [
        device("owner", true, None),
        device("beta-only", true, Some(&["beta"])),
        device("alpha-only", true, Some(&["alpha"])),
        device("no-usage", false, None),
    ]
    .into_iter()
    .map(|grant| rig.client(grant))
    .collect();
    let session = rig.new_session(devices[0]);
    let mut model = Model::default();
    for op in ops {
        let wall = WALL_MS + rig.now;
        match *op {
            Op::Call { at, kind } => call(&mut rig, &mut model, &devices, at, kind)?,
            Op::Say {
                kind,
                used,
                resets,
                in_answer,
            } => {
                let seconds = resets.map(|at| WALL_MS / 1_000 + RESETS_AFTER_S[at]);
                let meta = word(KINDS[kind].0, USED[used], seconds);
                let (during, answer) = if in_answer {
                    (None, Some(meta))
                } else {
                    (Some(meta), None)
                };
                rig.turn(devices[0], &session, during, answer);
                if model.say(kind, used, resets) {
                    model.tell(1);
                }
            }
            Op::Tick(ms) => {
                rig.advance(u64::from(ms));
                if model.watchers.iter().any(|watching| *watching) {
                    let passed = model.resets_between(wall, WALL_MS + rig.now);
                    model.tell(passed);
                }
            }
        }
        for (at, conn) in devices.iter().enumerate() {
            let told = rig.told(*conn);
            prop_assert!(told.iter().all(|entry| entry["harness"] == "alpha"));
            prop_assert_eq!(
                told.len(),
                model.told[at],
                "device {} told once per change",
                at
            );
            model.told[at] = 0;
        }
    }
    Ok(())
}

fn config() -> Config {
    Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_board_answers_once_shows_each_device_its_own_and_tells_each_change_once(
        ops in proptest::collection::vec(op(), 1..60)
    ) {
        check(&ops)?;
    }
}

#[test]
fn the_model_counts_a_shared_reset_moment_once() {
    let mut model = Model::default();
    model.say(0, 1, Some(1));
    model.say(1, 2, Some(1));
    let at = (WALL_MS / 1_000 + RESETS_AFTER_S[1]) * 1_000;
    assert_eq!(model.resets_between(WALL_MS, at), 1);
    assert_eq!(model.resets_between(at, at + 1), 0);
}

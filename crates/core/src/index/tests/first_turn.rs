//! A session the daemon made enters the list at its first turn, against a simple model (V1): until
//! a turn begins it is neither listed nor told nor given by `since`; its first turn lists it and
//! tells `created` once, at that moment; made and deleted with no turn, it is never told; one
//! already listed stays listed when it moves to another harness.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::ext::notifications::{Notify, SessionsChangedNote};
use localixd_contracts::ext::sessions::SessionOp;
use localixd_contracts::frame::ToClient;
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::TurnState;
use localixd_contracts::stream::Cursor;
use localixd_contracts::time::Now;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::super::Index;
use crate::effect::Effect;
use crate::harnesses::{HarnessEntry, Launch, Pool};
use crate::{ConnId, World, sessions};

fn harness(id: &str) -> HarnessId {
    HarnessId::try_from(id.to_owned()).unwrap_or_else(|_| unreachable!())
}

/// A world with harnesses `alpha` and `beta` and one client that may list everything.
fn world() -> World {
    let entry = |id: &str| HarnessEntry {
        summary: HarnessSummary {
            id: harness(id),
            name: id.to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec![id.to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: None,
        checked: crate::Checked::default(),
    };
    let pool = Pool::new(vec![entry("alpha"), entry("beta")], None);
    let mut world = World::new("0".to_owned(), pool, 1, 0);
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
        .peers
        .initialized(ConnId::new(1), crate::Speaks::Extension);
    world
}

/// One step of the sessions, as they raise it.
#[derive(Debug, Clone)]
enum Step {
    Made(&'static str),
    Turned(TurnState),
    Titled,
    Deleted,
}

/// Applies the event and returns what the client was told of the list: each change's op and id.
fn apply(
    index: &mut Index,
    world: &mut World,
    event: &sessions::Event,
) -> Vec<(SessionOp, String)> {
    world.now = Now::from_millis(world.now.as_millis() + 1);
    world.out.clear();
    index.own_event(world, event);
    world
        .out
        .iter()
        .filter_map(|effect| {
            let Effect::Client(_, ToClient::Notify { method, params }) = effect else {
                return None;
            };
            if *method != SessionsChangedNote::NAME {
                return None;
            }
            let op = serde_json::from_value(params["op"].clone()).ok()?;
            Some((op, params["sessionId"].as_str()?.to_owned()))
        })
        .collect()
}

fn event(step: &Step, id: &SessionId, world: &World, at: &str) -> sessions::Event {
    let session = id.clone();
    match step {
        Step::Made(on) => sessions::Event::Created {
            session,
            harness: harness(on),
            harness_session: format!("{on}-{}", id.as_str()),
            cwd: "/work".to_owned(),
        },
        Step::Turned(state) => sessions::Event::Turned {
            session,
            state: *state,
            at: world.now,
        },
        Step::Titled => sessions::Event::Titled {
            session,
            title: "a title".to_owned(),
        },
        Step::Deleted => sessions::Event::Deleted {
            session,
            harness: harness(at),
            harness_session: format!("{at}-{}", id.as_str()),
            cwd: "/work".to_owned(),
        },
    }
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Step::Made("alpha")),
        Just(Step::Made("beta")),
        Just(Step::Turned(TurnState::Running)),
        Just(Step::Turned(TurnState::Waiting)),
        Just(Step::Turned(TurnState::Idle)),
        Just(Step::Titled),
        Just(Step::Deleted),
    ]
}

#[test]
fn a_made_session_is_listed_and_told_created_once_at_its_first_turn() {
    let (mut index, mut world) = (Index::default(), world());
    let id = SessionId::new("s-1".to_owned());
    let made = event(&Step::Made("alpha"), &id, &world, "alpha");
    assert_eq!(apply(&mut index, &mut world, &made), vec![]);
    assert!(
        index.rows.get(&id).is_none(),
        "listed before its first turn"
    );
    let titled = event(&Step::Titled, &id, &world, "alpha");
    assert_eq!(apply(&mut index, &mut world, &titled), vec![]);
    let running = event(&Step::Turned(TurnState::Running), &id, &world, "alpha");
    let told = apply(&mut index, &mut world, &running);
    assert_eq!(told, vec![(SessionOp::Created, "s-1".to_owned())]);
    let row = index.rows.get(&id).cloned().unwrap();
    assert_eq!(
        row.title.as_deref(),
        Some("a title"),
        "what came before the turn is kept"
    );
    let idle = event(&Step::Turned(TurnState::Idle), &id, &world, "alpha");
    let told = apply(&mut index, &mut world, &idle);
    assert_eq!(told, vec![(SessionOp::Updated, "s-1".to_owned())]);
}

#[test]
fn a_session_made_and_deleted_with_no_turn_is_never_told_nor_given_by_since() {
    let (mut index, mut world) = (Index::default(), world());
    let id = SessionId::new("s-1".to_owned());
    let made = event(&Step::Made("alpha"), &id, &world, "alpha");
    let deleted = event(&Step::Deleted, &id, &world, "alpha");
    assert_eq!(apply(&mut index, &mut world, &made), vec![]);
    assert_eq!(apply(&mut index, &mut world, &deleted), vec![]);
    let changes = index.changes(&mut world);
    let zero = Cursor::new(changes.cursor().epoch().clone(), 0).unwrap();
    assert_eq!(changes.since(&zero, |_| true).changes, vec![]);
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(20_261_201),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_made_session_is_listed_from_its_first_turn_and_told_as_the_model_says(
        steps in proptest::collection::vec((0..3_u8, step()), 1..40)
    ) {
        let (mut index, mut world) = (Index::default(), world());
        // The model: each live session's harness, and whether it is listed.
        let mut live: BTreeMap<SessionId, &'static str> = BTreeMap::new();
        let mut listed: BTreeSet<SessionId> = BTreeSet::new();
        for (pick, step) in steps {
            let id = SessionId::new(format!("s-{pick}"));
            // The sessions raise a turn, a title or a deletion only of a session they hold.
            let made = if let Step::Made(on) = step { Some(on) } else { None };
            let Some(at) = live.get(&id).copied().or(made) else { continue };
            let expected: Vec<SessionOp> = match &step {
                Step::Made(on) => {
                    live.insert(id.clone(), on);
                    if listed.contains(&id) { vec![SessionOp::Updated] } else { vec![] }
                }
                Step::Turned(state) if !listed.contains(&id) && *state != TurnState::Idle => {
                    listed.insert(id.clone());
                    vec![SessionOp::Created]
                }
                Step::Turned(_) | Step::Titled => {
                    if listed.contains(&id) { vec![SessionOp::Updated] } else { vec![] }
                }
                Step::Deleted => {
                    live.remove(&id);
                    if listed.remove(&id) { vec![SessionOp::Deleted] } else { vec![] }
                }
            };
            let event = event(&step, &id, &world, at);
            let told = apply(&mut index, &mut world, &event);
            let expected: Vec<(SessionOp, String)> =
                expected.into_iter().map(|op| (op, id.as_str().to_owned())).collect();
            prop_assert_eq!(told, expected, "{:?} of {:?}", step, id);
            for pick in 0..3_u8 {
                let id = SessionId::new(format!("s-{pick}"));
                prop_assert_eq!(index.rows.get(&id).is_some(), listed.contains(&id), "{:?}", id);
            }
        }
    }
}

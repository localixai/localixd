//! What the sessions tell the other machines, each raised exactly at its edge: `Created` when the
//! store gives the id, `Turned` only when the list-visible turn changes, `Titled` when the title
//! changes, `Deleted` after the harness deleted it. The sessions machine is driven alone on a
//! world, its asks answered here as the harness and the store would.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{ReqId, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::meta::TurnState;
use serde_json::{Value, json};

use super::events_fakes::{harness_answer, store};
use super::{Call, Event, HarnessCall, HarnessNote, Sessions};
use crate::effect::Effect;
use crate::harnesses::{HarnessEntry, Launch, Pool};
use crate::io::{FolderRead, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::route::{Family, Parsed};
use crate::{ConnId, HarnessConn, World, index};

fn fake() -> HarnessId {
    HarnessId::try_from("fake".to_owned()).unwrap()
}

fn world() -> World {
    let summary = HarnessSummary {
        id: fake(),
        name: "Fake".into(),
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    let launch = Some(Launch {
        argv: vec!["fake".into()],
        env: BTreeMap::new(),
    });
    let pool = Pool::new(
        vec![HarnessEntry {
            summary,
            launch,
            sessions_dir: None,
            checked: crate::Checked::default(),
        }],
        Some(fake()),
    );
    let mut world = World::new("0".into(), pool, 1, 0);
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
}

const ME: Caller = Caller {
    conn: ConnId::new(1),
    req: ReqId::new(1),
};

/// Carries out what the sessions asked: the harness answers `answer(method)`, the store a
/// record of `s-1`; the list hears every `Created` (`index::Event::Listed`) and `Titled`
/// (`index::Event::Retitled`). Answers the events the sessions raised, oldest first.
fn settle(
    world: &mut World,
    sessions: &mut Sessions,
    answer: &dyn Fn(&str) -> Value,
) -> Vec<Event> {
    let mut raised = Vec::new();
    loop {
        let effects: Vec<Effect> = std::mem::take(&mut world.out);
        let events: Vec<machine::Event> = world.events.drain(..).collect();
        if effects.is_empty() && events.is_empty() {
            return raised;
        }
        for event in events {
            if let machine::Event::Sessions(event) = &event {
                if let Event::Created { session, .. } = event {
                    world.emit(machine::Event::Index(index::Event::Listed(session.clone())));
                }
                if let Event::Titled { session, .. } = event {
                    world.emit(machine::Event::Index(index::Event::Retitled(
                        session.clone(),
                    )));
                }
                raised.push(event.clone());
            }
            sessions.event(world, &event);
        }
        for effect in effects {
            let (ask, reply) = match effect {
                Effect::Harness(conn, ToHarness::Initialize { ask, .. }) => {
                    world.asks.remove(&ask);
                    world.initialized(conn, Ok(json!({ "protocolVersion": 2 })));
                    continue;
                }
                Effect::Harness(_, ToHarness::Request { ask, method, .. }) => {
                    (ask, Reply::Rpc(Ok(answer(method))))
                }
                Effect::Store(ask, call) => (ask, Reply::Store(store(&call))),
                Effect::Read(ask, ReadCall::Folder(path)) => {
                    (ask, Reply::Read(ReadAnswer::Folder(FolderRead::Real(path))))
                }
                // No session file on this machine.
                Effect::Read(ask, ReadCall::Print(_)) => {
                    (ask, Reply::Read(ReadAnswer::Print(None)))
                }
                Effect::Harness(..)
                | Effect::Client(..)
                | Effect::CloseClient(_)
                | Effect::Spawn(_)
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
            if let Some(asked) = world.asks.remove(&ask)
                && let machine::Waiting::Sessions(waiting) = asked.waiting
            {
                sessions.answered(world, waiting, reply);
            }
        }
    }
}

fn call(method: &str, params: Value) -> Call {
    match Call::parse(method, params) {
        Parsed::Mine(call) => call.unwrap(),
        Parsed::Other(_) => panic!("{method} is not the sessions'"),
    }
}

fn made() -> (World, Sessions, Vec<Event>) {
    let (mut world, mut sessions) = (world(), Sessions::default());
    sessions.call(
        &mut world,
        ME,
        call("session/new", json!({ "cwd": "/w", "mcpServers": [] })),
    );
    let raised = settle(&mut world, &mut sessions, &harness_answer);
    (world, sessions, raised)
}

fn update(world: &mut World, sessions: &mut Sessions, update: &Value) -> Vec<Event> {
    let note = match HarnessNote::parse(
        "session/update",
        json!({ "sessionId": "h-1", "update": update }),
    ) {
        Parsed::Mine(note) => note.unwrap(),
        Parsed::Other(_) => panic!("not an update"),
    };
    sessions.harness_note(world, HarnessConn::new(1), note);
    settle(world, sessions, &harness_answer)
}

fn turned(events: &[Event]) -> Vec<TurnState> {
    events
        .iter()
        .filter_map(|event| {
            if let Event::Turned { state, .. } = event {
                Some(*state)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn created_is_raised_once_when_the_store_gives_the_id_and_the_answer_waits_for_the_list() {
    let (world, sessions, raised) = made();
    let created = Event::Created {
        session: SessionId::new("s-1".into()),
        harness: fake(),
        harness_session: "h-1".into(),
        cwd: "/w".into(),
    };
    assert_eq!(raised, vec![created]);
    assert_eq!(sessions.announcing(), 0);
    drop(world);
}

#[test]
fn turned_is_raised_only_when_the_turn_as_a_list_shows_it_changes() {
    let (mut world, mut sessions, _) = made();
    assert_eq!(
        turned(&update(
            &mut world,
            &mut sessions,
            &json!({ "sessionUpdate": "state_update", "state": "running" })
        )),
        [TurnState::Running]
    );
    assert_eq!(
        turned(&update(
            &mut world,
            &mut sessions,
            &json!({ "sessionUpdate": "state_update", "state": "running" })
        )),
        []
    );
    let ask = json!({ "sessionId": "h-1", "title": "ls?", "options": [{ "optionId": "y", "name": "Yes", "kind": "allow_once" }] });
    let call = match HarnessCall::parse("session/request_permission", ask) {
        Parsed::Mine(call) => call.unwrap(),
        Parsed::Other(_) => panic!(),
    };
    assert!(matches!(call, HarnessCall::Permission(..)));
    sessions.harness_call(
        &mut world,
        HarnessCaller {
            conn: HarnessConn::new(1),
            req: ReqId::new(5),
        },
        call,
    );
    assert_eq!(
        turned(&settle(&mut world, &mut sessions, &harness_answer)),
        [TurnState::Waiting]
    );
    sessions.note(
        &mut world,
        ME.conn,
        super::Note::Cancel(serde_json::from_value(json!({ "sessionId": "s-1" })).unwrap()),
    );
    assert_eq!(
        turned(&settle(&mut world, &mut sessions, &harness_answer)),
        [TurnState::Running]
    );
    assert_eq!(
        turned(&update(
            &mut world,
            &mut sessions,
            &json!({ "sessionUpdate": "state_update", "state": "idle" })
        )),
        [TurnState::Idle]
    );
    assert_eq!(
        turned(&update(
            &mut world,
            &mut sessions,
            &json!({ "sessionUpdate": "state_update", "state": "idle" })
        )),
        []
    );
}

#[test]
fn titled_is_raised_when_the_harness_gives_another_title() {
    let (mut world, mut sessions, _) = made();
    let info = |title: &str| json!({ "sessionUpdate": "session_info_update", "title": title });
    let titled = |events: Vec<Event>| {
        events
            .into_iter()
            .filter(|event| matches!(event, Event::Titled { .. }))
            .count()
    };
    assert_eq!(titled(update(&mut world, &mut sessions, &info("a"))), 1);
    assert_eq!(titled(update(&mut world, &mut sessions, &info("a"))), 0);
    assert_eq!(titled(update(&mut world, &mut sessions, &info("b"))), 1);
}

#[test]
fn deleted_is_raised_after_the_harness_deleted_it() {
    let (mut world, mut sessions, _) = made();
    sessions.call(
        &mut world,
        ME,
        call("session/delete", json!({ "sessionId": "s-1" })),
    );
    let raised = settle(&mut world, &mut sessions, &harness_answer);
    let deleted = Event::Deleted {
        session: SessionId::new("s-1".into()),
        harness: fake(),
        harness_session: "h-1".into(),
        cwd: "/w".into(),
    };
    assert_eq!(raised, vec![deleted]);
    assert!(sessions.is_empty());
}

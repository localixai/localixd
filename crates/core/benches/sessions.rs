//! The sessions' hot paths, with budgets (V7): a session opened from its tail when the harness
//! replays a 21 MB history, a page of that history, and a burst of 1,000 text chunks of one message
//! merged into one update. `cargo bench -p localixd-core --bench sessions` fails when a median is
//! over its budget.
//!
//! The budgets: the core is one task for every connection (P2), so what a call costs is what
//! every other client waits. A tail open takes in the whole replay (the harness has no other way
//! to give it) and keeps its newest 16 MiB as the book: 21 MB is a long day's session, opened
//! rarely; 400 ms is about the network's own time to send a phone the 2 MiB tail, so it never
//! doubles what a person waits. A history page is read whenever a person scrolls up: 2 ms, a
//! tenth of a phone's frame. A burst of 1,000 chunks is a fast model's answer of a few seconds,
//! merged once each 12 ms: 10 ms for all of it, under one frame.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::time::Now;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, FolderRead, HarnessConn, HarnessEntry, Input, Launch,
    ReadAnswer, ReadCall, StoreAnswer, StoreCall,
};
use serde_json::{Value, json};

const TAIL: Duration = Duration::from_millis(400);
const PAGE: Duration = Duration::from_millis(2);
const BURST: Duration = Duration::from_millis(10);
/// The history the harness replays, in bytes of text.
const HISTORY: usize = 21_000_000;
/// The text of one message of it.
const MESSAGE: usize = 2_000;

#[expect(
    clippy::panic,
    reason = "a bench cannot measure a fixture that does not hold"
)]
fn must<T>(value: Option<T>, what: &str) -> T {
    value.unwrap_or_else(|| panic!("the bench's fixture failed: {what}"))
}

fn fake() -> HarnessId {
    must(HarnessId::try_from("fake".to_owned()).ok(), "a harness id")
}

/// A core, its harness, and everything it said, carried out at once but the harness's requests,
/// which wait for the bench.
struct Rig {
    core: Core,
    now: u64,
    harness: Option<HarnessConn>,
    asked: Vec<(AskId, &'static str)>,
    told: Vec<(ConnId, ToClient)>,
    next: u64,
}

impl Rig {
    fn new() -> Self {
        let summary = HarnessSummary {
            id: fake(),
            name: "Fake".to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        };
        let launch = Launch {
            argv: vec!["fake".to_owned()],
            env: BTreeMap::new(),
        };
        let core = Core::new(Boot {
            version: "0.1.0".to_owned(),
            harnesses: vec![HarnessEntry {
                summary,
                launch: Some(launch),
                sessions_dir: None,
                checked: localixd_core::Checked::default(),
            }],
            default_harness: Some(fake()),
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 1,
            wall_ms: 1_764_288_000_000,
            access: localixd_core::access::Settings::default(),
            facts: BTreeMap::new(),
            learn_in: None,
            limits: BTreeMap::new(),
            rules: BTreeMap::new(),
        });
        Self {
            core,
            now: 0,
            harness: None,
            asked: Vec::new(),
            told: Vec::new(),
            next: 0,
        }
    }

    fn feed(&mut self, input: Input) {
        let effects: Vec<Effect> = self.core.on(Now::from_millis(self.now), input).collect();
        for effect in effects {
            let next = match effect {
                Effect::Spawn(spawn) => {
                    self.harness = Some(spawn.conn);
                    None
                }
                Effect::Harness(conn, ToHarness::Initialize { ask, .. }) => {
                    let result = Ok(json!({ "protocolVersion": 2 }));
                    Some(Input::from_harness(conn, Inbound::Answer { ask, result }))
                }
                Effect::Harness(_, ToHarness::Request { ask, method, .. }) => {
                    self.asked.push((ask, method));
                    None
                }
                Effect::Store(ask, call) => Some(Input::Store(ask, stored(&call))),
                Effect::Read(ask, ReadCall::Folder(path)) => {
                    Some(Input::Read(ask, ReadAnswer::Folder(FolderRead::Real(path))))
                }
                // No session file on this machine.
                Effect::Read(ask, ReadCall::Print(_)) => {
                    Some(Input::Read(ask, ReadAnswer::Print(None)))
                }
                Effect::Client(conn, frame) => {
                    self.told.push((conn, frame));
                    None
                }
                Effect::Harness(..)
                | Effect::CloseClient(_)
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
                | Effect::Devices(..) => None,
            };
            if let Some(input) = next {
                self.feed(input);
            }
        }
    }

    fn client(&mut self, conn: u64) -> ConnId {
        let conn = ConnId::new(conn);
        let grant = Box::new(DeviceGrant::owner());
        self.feed(Input::Client(conn, ClientEvent::Opened(grant)));
        let info = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "b", "version": "0" } });
        self.request(conn, "initialize", info);
        conn
    }

    fn request(&mut self, conn: ConnId, method: &str, params: Value) {
        self.next += 1;
        let req = ReqId::new(self.next);
        let method = method.to_owned();
        self.feed(Input::from_client(
            conn,
            Inbound::Request {
                req,
                method,
                params,
            },
        ));
    }

    /// The harness answers the oldest request of `method` it was sent.
    fn answer(&mut self, method: &str, result: Value) {
        let at = must(self.asked.iter().position(|(_, of)| *of == method), method);
        let (ask, _) = self.asked.remove(at);
        let conn = must(self.harness, "a harness");
        self.feed(Input::from_harness(
            conn,
            Inbound::Answer {
                ask,
                result: Ok(result),
            },
        ));
    }

    fn update(&mut self, update: Value) {
        let conn = must(self.harness, "a harness");
        let mut params = json!({ "sessionId": "h-1" });
        params["update"] = update;
        let method = "session/update".to_owned();
        self.feed(Input::from_harness(
            conn,
            Inbound::Notification { method, params },
        ));
    }
}

fn stored(call: &StoreCall) -> StoreAnswer {
    match call {
        StoreCall::IdFor { .. } => StoreAnswer::Id(SessionId::new("s-1".to_owned())),
        StoreCall::Get(_) => StoreAnswer::Record(None),
        StoreCall::Find { .. } => StoreAnswer::Found(None),
        StoreCall::Facts(_) => StoreAnswer::Facts(Box::default()),
        StoreCall::Records(_) => StoreAnswer::Records(Vec::new()),
        StoreCall::Rebind { .. }
        | StoreCall::Remove(_)
        | StoreCall::Rename { .. }
        | StoreCall::Keep(_)
        | StoreCall::SaveFacts { .. } => StoreAnswer::Done,
    }
}

fn text(message: &str, kind: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "messageId": message, "content": { "type": "text", "text": text } })
}

/// The replay of a 21 MB history: turns of a person's message and an agent's answer.
fn history() -> Vec<Value> {
    let words = "word ".repeat(MESSAGE / 5);
    (0..HISTORY / MESSAGE / 2)
        .flat_map(|turn| {
            [
                text(&format!("u{turn}"), "user_message", &words),
                text(&format!("a{turn}"), "agent_message", &words),
            ]
        })
        .collect()
}

/// A session made, open in its harness, watched by client 1.
fn made() -> Rig {
    let mut rig = Rig::new();
    let me = rig.client(1);
    rig.request(
        me,
        "session/new",
        json!({ "cwd": "/work", "mcpServers": [] }),
    );
    rig.answer(
        "session/new",
        json!({ "sessionId": "h-1", "configOptions": [] }),
    );
    rig
}

/// Client `conn` opens the session from its last turn; the harness replays `history`.
fn open_tail(rig: &mut Rig, conn: u64, history: &[Value]) -> ConnId {
    let conn = rig.client(conn);
    let tail = json!({ "type": "_ai.localix/tail", "turns": 1 });
    let params =
        json!({ "sessionId": "s-1", "cwd": "/work", "mcpServers": [], "replayFrom": tail });
    rig.request(conn, "session/resume", params);
    for update in history {
        rig.update(update.clone());
    }
    rig.update(json!({ "sessionUpdate": "replay_complete" }));
    rig.answer("session/resume", json!({ "configOptions": [] }));
    conn
}

/// The `older` mark the tail's `replay_complete` said.
fn older(rig: &Rig) -> Value {
    let marks = rig.told.iter().rev().find_map(|(_, frame)| match frame {
        ToClient::Notify { params, .. } => {
            params["_meta"]["ai.localix/history"].get("older").cloned()
        }
        ToClient::Answer { .. } | ToClient::Ask { .. } | ToClient::Withdraw(_) => None,
    });
    must(marks, "a mark of older history")
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let history = history();

    let mut rig = made();
    let mut conn = 10;
    bench.measure("sessions/open-tail-21mb", TAIL, || {
        conn += 1;
        let opened = open_tail(&mut rig, conn, &history);
        rig.feed(Input::from_client(opened, Inbound::Closed));
        rig.told.clear();
    });

    let mut rig = made();
    let reader = open_tail(&mut rig, 2, &history);
    let before = older(&rig);
    let page = json!({ "sessionId": "s-1", "before": before, "turns": 5 });
    bench.measure("sessions/history-page", PAGE, || {
        rig.request(reader, "_ai.localix/session/history", page.clone());
        black_box(rig.told.pop());
    });

    let mut rig = made();
    rig.update(json!({ "sessionUpdate": "state_update", "state": "running" }));
    bench.measure("sessions/merge-1000-chunks", BURST, || {
        for _ in 0..1_000 {
            rig.update(text("a-burst", "agent_message_chunk", "word "));
        }
        rig.now += 12;
        rig.feed(Input::Due);
        rig.told.clear();
    });

    bench.finish()
}

//! A core with two harnesses, `alpha` (it says its usage in `_meta` by [`limits`]) and `beta`
//! (no `limits`), clients of any grant, and a clock the test moves. A harness answers
//! `initialize`, `session/new` and `session/prompt`, so a test runs turns and says what it likes
//! in their `_meta`; the store and the folders answer at once. What the core sent each client is
//! kept until the test takes it.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::HarnessFacts;
use localixd_contracts::time::Now;
use localixd_core::sessions::Rules;
use localixd_core::usage::{Ask, Limits, Named, Resets, ResetsIn, UsedOf, WindowAt};
use localixd_core::{
    AskFailure, Boot, Checked, ClientEvent, ConnId, Core, Effect, FolderRead, HarnessConn,
    HarnessEntry, Input, Launch, Log, ReadAnswer, ReadCall, StoreAnswer, StoreCall,
};
use serde_json::{Value, json};

#[path = "rig/turns.rs"]
mod turns;

/// The wall clock at the rig's moment zero: 2025-11-28T00:00:00Z.
pub(crate) const WALL_MS: u64 = 1_764_288_000_000;

pub(crate) fn id(text: &str) -> HarnessId {
    HarnessId::try_from(text.to_owned()).unwrap()
}

fn entry(name: &str) -> HarnessEntry {
    HarnessEntry {
        summary: HarnessSummary {
            id: id(name),
            name: name.to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec!["fake".to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: None,
        checked: Checked::default(),
    }
}

/// What one client got.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Got {
    Answer(ReqId, Result<Value, i32>),
    Note(&'static str, Value),
}

pub(crate) struct Rig {
    core: Core,
    pub(crate) now: u64,
    conns: u64,
    reqs: u64,
    ids: u64,
    harness: Option<HarnessConn>,
    asked: Vec<(AskId, &'static str)>,
    got: BTreeMap<ConnId, Vec<Got>>,
    pub(crate) logs: Vec<Log>,
    /// Each harness's program the core asked, not answered yet.
    pub(crate) asks: Vec<(AskId, Ask)>,
    /// Each change the core kept in a harness's facts, in order.
    pub(crate) kept: Vec<(HarnessId, HarnessFacts)>,
}

/// The key of `alpha`'s word in `_meta`: a made-up vendor's.
pub(crate) const KEY: &str = "vendor.example/limit";

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

/// `alpha`'s `limits`: its word at `_meta[KEY]`, `{ kind, used (0 to 1), resets (seconds) }`,
/// its windows `short` (the daemon's `five_hour`) and `long` (`weekly`).
pub(crate) fn limits() -> Limits {
    let named = |id: &str, label: &str| Named {
        id: id.to_owned().try_into().unwrap(),
        label: label.to_owned(),
    };
    Limits {
        at: path(&[KEY]),
        window: WindowAt::One(path(&["kind"])),
        used: path(&["used"]),
        used_of: UsedOf::One,
        resets: Some(Resets {
            at: path(&["resets"]),
            unit: ResetsIn::Seconds,
        }),
        windows: BTreeMap::from([
            ("short".to_owned(), named("five_hour", "5-hour")),
            ("long".to_owned(), named("weekly", "Weekly")),
        ]),
        ask: None,
    }
}

/// `alpha`'s word on one window, as its `_meta` carries it.
pub(crate) fn word(kind: &str, used: f64, resets: Option<u64>) -> Value {
    let mut word = json!({ "kind": kind, "used": used });
    if let Some(resets) = resets {
        word["resets"] = json!(resets);
    }
    json!({ KEY: word, "traceparent": "00-t" })
}

impl Rig {
    /// `alpha` with [`limits`], `beta` without.
    pub(crate) fn new() -> Self {
        Self::ruled(BTreeMap::new())
    }

    /// [`Rig::new`] with each harness's `rules` (its mode values and subagents, `tests/rules.rs`).
    pub(crate) fn ruled(rules: BTreeMap<HarnessId, Rules>) -> Self {
        let limits = BTreeMap::from([(id("alpha"), limits())]);
        Self::booted(limits, BTreeMap::new(), rules)
    }

    /// `alpha` and `beta` with these `limits`, `rules`, and `facts` kept by an earlier run.
    pub(crate) fn booted(
        limits: BTreeMap<HarnessId, Limits>,
        facts: BTreeMap<HarnessId, HarnessFacts>,
        rules: BTreeMap<HarnessId, Rules>,
    ) -> Self {
        let boot = Boot {
            version: "0.1.0".to_owned(),
            harnesses: vec![entry("alpha"), entry("beta")],
            default_harness: Some(id("alpha")),
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 3,
            wall_ms: WALL_MS,
            access: localixd_core::access::Settings::default(),
            facts,
            learn_in: None,
            limits,
            rules,
        };
        Self {
            core: Core::new(boot),
            now: 0,
            conns: 0,
            reqs: 0,
            ids: 0,
            harness: None,
            asked: Vec::new(),
            got: BTreeMap::new(),
            logs: Vec::new(),
            asks: Vec::new(),
            kept: Vec::new(),
        }
    }

    /// The program's answer to the core's `ask`.
    pub(crate) fn answer_ask(&mut self, ask: AskId, answer: Result<Value, AskFailure>) {
        self.feed(Input::Read(ask, ReadAnswer::Asked(answer)));
    }

    pub(crate) fn feed(&mut self, input: Input) {
        let effects: Vec<Effect> = self.core.on(Now::from_millis(self.now), input).collect();
        let mut then = Vec::new();
        for effect in effects {
            match effect {
                Effect::Client(conn, ToClient::Answer { req, result }) => {
                    let result = result.map_err(|error| i32::from(error.code));
                    self.got
                        .entry(conn)
                        .or_default()
                        .push(Got::Answer(req, result));
                }
                Effect::Client(conn, ToClient::Notify { method, params }) => {
                    self.got
                        .entry(conn)
                        .or_default()
                        .push(Got::Note(method, params));
                }
                Effect::Spawn(spawn) => self.harness = Some(spawn.conn),
                Effect::Harness(conn, ToHarness::Initialize { ask, .. }) => {
                    let ready =
                        json!({ "protocolVersion": 2, "info": { "name": "f", "version": "0" } });
                    then.push(Input::from_harness(
                        conn,
                        Inbound::Answer {
                            ask,
                            result: Ok(ready),
                        },
                    ));
                }
                Effect::Harness(_, ToHarness::Request { ask, method, .. }) => {
                    self.asked.push((ask, method));
                }
                Effect::Store(ask, call) => then.push(Input::Store(ask, self.store(&call))),
                Effect::Read(ask, ReadCall::Folder(path)) => {
                    then.push(Input::Read(ask, ReadAnswer::Folder(FolderRead::Real(path))));
                }
                Effect::Read(ask, ReadCall::Print(_)) => {
                    then.push(Input::Read(ask, ReadAnswer::Print(None)));
                }
                Effect::Read(ask, ReadCall::Ask(call)) => self.asks.push((ask, *call)),
                Effect::Log(log) => self.logs.push(log),
                Effect::Client(..)
                | Effect::Read(..)
                | Effect::Harness(..)
                | Effect::CloseClient(_)
                | Effect::Stop(_)
                | Effect::Git(..)
                | Effect::Watch(_)
                | Effect::Devices(..)
                | Effect::Exit => {}
            }
        }
        for input in then {
            self.feed(input);
        }
    }

    fn store(&mut self, call: &StoreCall) -> StoreAnswer {
        if let StoreCall::SaveFacts { harness, change } = call {
            self.kept.push((harness.clone(), (**change).clone()));
        }
        match call {
            StoreCall::IdFor { .. } => {
                self.ids += 1;
                StoreAnswer::Id(SessionId::new(format!("s-{}", self.ids)))
            }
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

    /// The clock moves `ms` on; each due moment on the way comes at its own time.
    pub(crate) fn advance(&mut self, ms: u64) {
        let until = self.now + ms;
        while let Some(due) = self.core.next_due().filter(|due| due.as_millis() <= until) {
            self.now = self.now.max(due.as_millis());
            self.feed(Input::Due);
        }
        self.now = until;
    }

    /// The next moment the core keeps due, in the rig's milliseconds.
    pub(crate) fn next_due(&self) -> Option<u64> {
        self.core.next_due().map(Now::as_millis)
    }

    /// A client of `grant`, opened and initialized.
    pub(crate) fn client(&mut self, grant: DeviceGrant) -> ConnId {
        self.conns += 1;
        let conn = ConnId::new(self.conns);
        self.feed(Input::Client(conn, ClientEvent::Opened(Box::new(grant))));
        let info = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "t", "version": "0" } });
        self.request(conn, "initialize", info);
        self.got.remove(&conn);
        conn
    }

    pub(crate) fn owner(&mut self) -> ConnId {
        self.client(DeviceGrant::owner())
    }

    pub(crate) fn request(&mut self, conn: ConnId, method: &str, params: Value) -> ReqId {
        self.reqs += 1;
        let req = ReqId::new(self.reqs);
        let frame = Inbound::Request {
            req,
            method: method.to_owned(),
            params,
        };
        self.feed(Input::from_client(conn, frame));
        req
    }

    /// The answer `conn` got to `req`, if any, taken.
    pub(crate) fn answer(&mut self, conn: ConnId, req: ReqId) -> Option<Result<Value, i32>> {
        let got = self.got.entry(conn).or_default();
        let at = got
            .iter()
            .position(|got| matches!(got, Got::Answer(of, _) if *of == req))?;
        match got.remove(at) {
            Got::Answer(_, result) => Some(result),
            Got::Note(..) => None,
        }
    }

    /// A call and its answer, which must come now.
    pub(crate) fn call(&mut self, conn: ConnId, method: &str, params: Value) -> Value {
        let req = self.request(conn, method, params);
        self.answer(conn, req).unwrap().unwrap()
    }

    /// The `_ai.localix/usage/changed` figures `conn` was sent, taken, in order.
    pub(crate) fn told(&mut self, conn: ConnId) -> Vec<Value> {
        let got = self.got.entry(conn).or_default();
        let mut told = Vec::new();
        got.retain(|got| match got {
            Got::Note("_ai.localix/usage/changed", params) => {
                told.push(params["usage"][0].clone());
                false
            }
            Got::Note(..) | Got::Answer(..) => true,
        });
        told
    }

    /// The params of every `method` notification `conn` was sent, taken, in order.
    pub(crate) fn notes(&mut self, conn: ConnId, method: &str) -> Vec<Value> {
        let got = self.got.entry(conn).or_default();
        let mut notes = Vec::new();
        got.retain(|got| match got {
            Got::Note(of, params) if *of == method => {
                notes.push(params.clone());
                false
            }
            Got::Note(..) | Got::Answer(..) => true,
        });
        notes
    }
}

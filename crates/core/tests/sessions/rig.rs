//! A core driven as a client would drive the daemon (an in-process core and test clients),
//! sans IO: clients are connection numbers, the harness is whatever the test answers
//! (every request it is sent waits in `asked` until the test says), the store is a map. Every
//! effect lands where a test can look at it.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::{HarnessFacts, SessionRecord};
use localixd_contracts::time::Now;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, FolderRead, HarnessConn, HarnessEntry, Input, Launch,
    Print, ReadAnswer, ReadCall,
};
use serde_json::{Value, json};

/// A request the harness was sent and not answered yet.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    /// The harness process it was sent to.
    pub(crate) conn: HarnessConn,
    pub(crate) ask: AskId,
    pub(crate) method: &'static str,
    pub(crate) params: Value,
}

/// What [`Rig::answer_to`] says of a request never answered.
pub(crate) const NO_ANSWER: i32 = i32::MIN;

/// What one client was sent, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Got {
    Answer(ReqId, Result<Value, i32>),
    Note(&'static str, Value),
    Ask(AskId, &'static str, Value),
    Withdraw(AskId),
}

pub(crate) struct Rig {
    pub(crate) core: Core,
    pub(crate) now: u64,
    pub(crate) harness: Option<HarnessConn>,
    /// Which harness each process started is.
    pub(crate) spawned: BTreeMap<HarnessConn, String>,
    pub(crate) asked: Vec<Asked>,
    pub(crate) notified: Vec<(&'static str, Value)>,
    pub(crate) got: BTreeMap<ConnId, Vec<Got>>,
    pub(crate) records: BTreeMap<String, SessionRecord>,
    /// The machine's session files by path, as a print read finds them; the paths read, in order.
    pub(crate) prints: BTreeMap<String, Print>,
    pub(crate) printed: Vec<String>,
    next_req: u64,
    pub(crate) conns: u64,
    pub(crate) store_ids: u64,
    /// The harnesses it was booted with, and each one's facts as saved: what a daemon started
    /// again on the same folder boots with (`Rig::restarted`).
    pub(crate) harnesses: Vec<HarnessEntry>,
    pub(crate) facts: BTreeMap<HarnessId, HarnessFacts>,
    /// The `data` of each error a client was answered, by its request.
    pub(crate) refusals: BTreeMap<ReqId, Value>,
    /// While set, the store's calls wait here unanswered (`Rig::release_store`).
    pub(crate) store_held: Option<Vec<(AskId, localixd_core::StoreCall)>>,
    /// Whether the core said `Effect::Exit`.
    pub(crate) exited: bool,
    /// How many harness stops the core asked for.
    pub(crate) stops: usize,
    /// The `capabilities` the harness answers `initialize` with (none when null).
    pub(crate) harness_caps: Value,
    /// What the core answered the harness's own requests, by their number.
    pub(crate) harness_answers: BTreeMap<ReqId, Result<Value, i32>>,
}

pub(crate) const CWD: &str = "/work";

fn harness_id(id: &str) -> HarnessId {
    HarnessId::try_from(id.to_owned()).unwrap()
}

/// A harness that can run here, named as its id with a capital first letter.
fn entry(id: &str, sessions_dir: Option<&str>) -> HarnessEntry {
    let mut name = id.to_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let summary = HarnessSummary {
        id: harness_id(id),
        name,
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    HarnessEntry {
        summary,
        launch: Some(Launch {
            argv: vec![id.into()],
            env: BTreeMap::new(),
        }),
        sessions_dir: sessions_dir.map(str::to_owned),
        checked: localixd_core::Checked::default(),
    }
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self::following(None)
    }

    /// A rig whose harness keeps its sessions in `sessions_dir`: their files are followed.
    pub(crate) fn following(sessions_dir: Option<&str>) -> Self {
        Self::of(vec![entry("fake", sessions_dir)])
    }

    /// A rig with these harnesses, each able to run here; the first is the default.
    pub(crate) fn with_harnesses(ids: &[&str]) -> Self {
        Self::of(ids.iter().map(|id| entry(id, None)).collect())
    }

    fn of(harnesses: Vec<HarnessEntry>) -> Self {
        Self::booted(harnesses, BTreeMap::new())
    }

    /// A core booted with `harnesses` and the facts earlier runs saved.
    pub(crate) fn booted(
        harnesses: Vec<HarnessEntry>,
        facts: BTreeMap<HarnessId, HarnessFacts>,
    ) -> Self {
        let default_harness = harnesses.first().map(|entry| entry.summary.id.clone());
        let boot = Boot {
            version: "0.1.0".into(),
            harnesses: harnesses.clone(),
            default_harness,
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 7,
            wall_ms: 1_700_000_000_000,
            access: localixd_core::access::Settings::default(),
            facts: facts.clone(),
            learn_in: None,
            limits: BTreeMap::new(),
            rules: BTreeMap::new(),
        };
        Self {
            core: Core::new(boot),
            now: 0,
            harness: None,
            spawned: BTreeMap::new(),
            asked: Vec::new(),
            notified: Vec::new(),
            got: BTreeMap::new(),
            records: BTreeMap::new(),
            prints: BTreeMap::new(),
            printed: Vec::new(),
            next_req: 0,
            conns: 0,
            store_ids: 0,
            harnesses,
            facts,
            refusals: BTreeMap::new(),
            store_held: None,
            exited: false,
            stops: 0,
            harness_caps: Value::Null,
            harness_answers: BTreeMap::new(),
        }
    }

    /// Feeds one input and carries out every effect, the store's answers fed back at once.
    pub(crate) fn feed(&mut self, input: Input) {
        let effects: Vec<Effect> = self.core.on(Now::from_millis(self.now), input).collect();
        let mut stored = Vec::new();
        for effect in effects {
            match effect {
                Effect::Client(conn, frame) => {
                    let got = self.got_of(frame);
                    self.got.entry(conn).or_default().push(got);
                }
                Effect::Spawn(spawn) => {
                    self.harness = Some(spawn.conn);
                    self.spawned
                        .insert(spawn.conn, spawn.harness.as_str().to_owned());
                }
                Effect::Harness(conn, ToHarness::Initialize { ask, .. }) => {
                    let mut answer =
                        json!({ "protocolVersion": 2, "info": { "name": "fake", "version": "0" } });
                    if !self.harness_caps.is_null() {
                        answer["capabilities"] = self.harness_caps.clone();
                    }
                    stored.push(Input::from_harness(
                        conn,
                        Inbound::Answer {
                            ask,
                            result: Ok(answer),
                        },
                    ));
                }
                Effect::Harness(
                    conn,
                    ToHarness::Request {
                        ask,
                        method,
                        params,
                    },
                ) => {
                    self.asked.push(Asked {
                        conn,
                        ask,
                        method,
                        params,
                    });
                }
                Effect::Harness(_, ToHarness::Notify { method, params }) => {
                    self.notified.push((method, params));
                }
                Effect::Store(ask, call) => match &mut self.store_held {
                    Some(held) => held.push((ask, call)),
                    None => stored.push(Input::Store(ask, self.store(call))),
                },
                Effect::Exit => self.exited = true,
                Effect::Harness(_, ToHarness::Answer { req, result }) => {
                    let result = result.map_err(|error| i32::from(error.code));
                    self.harness_answers.insert(req, result);
                }
                Effect::Stop(_) => self.stops += 1,
                Effect::CloseClient(_)
                | Effect::Log(_)
                | Effect::Devices(..)
                | Effect::Watch(_)
                // The sessions' rig reads no files, git or machine: nothing answers.
                | Effect::Read(_, ReadCall::Files(_) | ReadCall::Machine | ReadCall::Harnesses { .. })
                | Effect::Git(..) => {}
                // The rig's folders are folders, by the path they were named by.
                Effect::Read(ask, ReadCall::Folder(path)) => {
                    let answer = ReadAnswer::Folder(FolderRead::Real(path));
                    stored.push(Input::Read(ask, answer));
                }
                Effect::Read(ask, ReadCall::Print(path)) => {
                    let print = self.prints.get(&path).copied();
                    self.printed.push(path);
                    stored.push(Input::Read(ask, ReadAnswer::Print(print)));
                }
            }
        }
        for input in stored {
            self.feed(input);
        }
    }

    /// What a client was sent, as a test reads it; an error's `data` kept by its request.
    fn got_of(&mut self, frame: ToClient) -> Got {
        match frame {
            ToClient::Answer { req, result } => {
                if let Err(error) = &result {
                    let data = error.data.clone().unwrap_or(Value::Null);
                    self.refusals.insert(req, data);
                }
                Got::Answer(req, result.map_err(|error| i32::from(error.code)))
            }
            ToClient::Notify { method, params } => Got::Note(method, params),
            ToClient::Ask {
                ask,
                method,
                params,
            } => Got::Ask(ask, method, params),
            ToClient::Withdraw(ask) => Got::Withdraw(ask),
        }
    }

    /// A client connects and says `initialize`.
    pub(crate) fn client(&mut self) -> ConnId {
        self.client_with(DeviceGrant::owner())
    }

    /// A client connects on a device with `grant` and says `initialize`.
    pub(crate) fn client_with(&mut self, grant: DeviceGrant) -> ConnId {
        self.conns += 1;
        let conn = ConnId::new(self.conns);
        self.feed(Input::Client(conn, ClientEvent::Opened(Box::new(grant))));
        let info = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "t", "version": "0" } });
        self.request(conn, "initialize", info);
        self.got.remove(&conn);
        conn
    }

    pub(crate) fn close(&mut self, conn: ConnId) {
        self.feed(Input::from_client(conn, Inbound::Closed));
    }

    pub(crate) fn request(&mut self, conn: ConnId, method: &str, params: Value) -> ReqId {
        self.next_req += 1;
        let req = ReqId::new(self.next_req);
        self.feed(Input::from_client(
            conn,
            Inbound::Request {
                req,
                method: method.to_owned(),
                params,
            },
        ));
        req
    }

    /// A client answers a question the core put to it.
    pub(crate) fn answer_ask(&mut self, conn: ConnId, ask: AskId, result: Value) {
        self.feed(Input::from_client(
            conn,
            Inbound::Answer {
                ask,
                result: Ok(result),
            },
        ));
    }

    /// The oldest request of `method` the harness was sent, taken.
    pub(crate) fn take(&mut self, method: &str) -> Asked {
        let at = self
            .asked
            .iter()
            .position(|asked| asked.method == method)
            .unwrap_or_else(|| {
                panic!(
                    "the harness was not asked {method}: {:?}",
                    self.asked.iter().map(|a| a.method).collect::<Vec<_>>()
                )
            });
        self.asked.remove(at)
    }

    pub(crate) fn was_asked(&self, method: &str) -> bool {
        self.asked.iter().any(|asked| asked.method == method)
    }

    /// The harness answers a request.
    pub(crate) fn answer(&mut self, asked: &Asked, result: Value) {
        self.feed(Input::from_harness(
            asked.conn,
            Inbound::Answer {
                ask: asked.ask,
                result: Ok(result),
            },
        ));
    }

    /// A session made through the harness: its id and the harness's own id of it.
    pub(crate) fn new_session(&mut self, conn: ConnId, theirs: &str) -> String {
        let req = self.request(conn, "session/new", json!({ "cwd": CWD, "mcpServers": [] }));
        let asked = self.take("session/new");
        self.answer(&asked, json!({ "sessionId": theirs, "configOptions": [] }));
        let got = self.drain(conn);
        Self::answer_to(&got, req).unwrap()["sessionId"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

//! A daemon's core with two harnesses, `alpha` (its sessions in `/sessions/alpha`, watched) and
//! `beta` (no folder), driven as the Bun daemon's tests drive theirs: each harness a fake that
//! keeps its own sessions, a store that numbers ids, every outcome delivered in order; a harness
//! can be held (its answers wait until released) to play a slow one, or made to fail
//! (`fault.rs`) to play one that cannot be read.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::time::Now;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, Ended, FolderRead, HarnessConn, HarnessEntry,
    HarnessEvent, Input, Launch, Level, ReadAnswer, ReadCall, WatchCall, WatchEvent,
};
use localixd_testkit::{FakeSessions, WALL_MS};

use crate::fault::Fault;
use crate::store::Records;
use serde_json::{Value, json};

pub(crate) const ALPHA: &str = "alpha";
pub(crate) const BETA: &str = "beta";
pub(crate) const ROOT: &str = "/sessions/alpha";

pub(crate) fn harness(id: &str) -> HarnessId {
    HarnessId::try_from(id.to_owned()).unwrap()
}

fn entry(id: &str, name: &str, sessions_dir: Option<&str>) -> HarnessEntry {
    HarnessEntry {
        summary: HarnessSummary {
            id: harness(id),
            name: name.to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec![id.to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: sessions_dir.map(str::to_owned),
        checked: localixd_core::Checked::default(),
    }
}

/// The driven core and its fakes.
pub(crate) struct Daemon {
    pub(crate) core: Core,
    pub(crate) now: u64,
    pub(crate) agents: BTreeMap<HarnessId, FakeSessions>,
    pub(crate) lists_asked: BTreeMap<HarnessId, usize>,
    pub(crate) followed: BTreeSet<HarnessId>,
    /// How many processes of each harness were started.
    pub(crate) spawned: BTreeMap<HarnessId, usize>,
    /// Every log line, by its event and its harness.
    pub(crate) logs: Vec<(&'static str, Option<String>, Level)>,
    pub(crate) faults: BTreeMap<HarnessId, Fault>,
    held: BTreeSet<HarnessId>,
    waiting: Vec<Input>,
    queue: VecDeque<Input>,
    conns: BTreeMap<HarnessConn, HarnessId>,
    store: Records,
    pub(crate) sent: Vec<(ConnId, ToClient)>,
    next_conn: u64,
    next_req: u64,
}

impl Daemon {
    pub(crate) fn new() -> Self {
        let boot = Boot {
            version: "0.1.0".to_owned(),
            harnesses: vec![entry(ALPHA, "Alpha", Some(ROOT)), entry(BETA, "Beta", None)],
            default_harness: Some(harness(ALPHA)),
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 7,
            wall_ms: WALL_MS,
            access: localixd_core::access::Settings::default(),
            facts: BTreeMap::new(),
            learn_in: None,
            limits: BTreeMap::new(),
            rules: BTreeMap::new(),
        };
        let agents = [ALPHA, BETA]
            .into_iter()
            .map(|id| (harness(id), FakeSessions::default()))
            .collect();
        Self {
            core: Core::new(boot),
            now: 1,
            agents,
            lists_asked: BTreeMap::new(),
            followed: BTreeSet::new(),
            spawned: BTreeMap::new(),
            logs: Vec::new(),
            faults: BTreeMap::new(),
            held: BTreeSet::new(),
            waiting: Vec::new(),
            queue: VecDeque::new(),
            conns: BTreeMap::new(),
            store: BTreeMap::new(),
            sent: Vec::new(),
            next_conn: 0,
            next_req: 0,
        }
    }

    pub(crate) fn agent(&mut self, id: &str) -> &mut FakeSessions {
        self.agents.get_mut(&harness(id)).unwrap()
    }

    /// Hands the core one input, then every outcome that follows, in order.
    pub(crate) fn feed(&mut self, input: Input) {
        self.queue.push_back(input);
        while let Some(input) = self.queue.pop_front() {
            let effects: Vec<Effect> = self.core.on(Now::from_millis(self.now), input).collect();
            for effect in effects {
                self.apply(effect);
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::Client(conn, frame) => self.sent.push((conn, frame)),
            Effect::Spawn(spawn) => {
                *self.spawned.entry(spawn.harness.clone()).or_default() += 1;
                self.conns.insert(spawn.conn, spawn.harness);
            }
            Effect::Stop(conn) => {
                // The process ends once stopped, as a real one does.
                let ended = Ended {
                    code: Some(0),
                    signal: None,
                    stopped: true,
                };
                self.queue
                    .push_back(Input::Harness(conn, HarnessEvent::Ended(ended)));
            }
            Effect::Log(log) => {
                let harness = log.fields.iter().find(|(name, _)| *name == "harness");
                let harness = harness.map(|(_, value)| value.clone());
                self.logs.push((log.event, harness, log.level));
            }
            Effect::Harness(conn, frame) => self.harness_frame(conn, frame),
            Effect::Store(ask, call) => {
                let answer = crate::store::answer(&mut self.store, call);
                self.queue.push_back(Input::Store(ask, answer));
            }
            Effect::Watch(WatchCall::Follow { harness, root }) => {
                assert_eq!(root, ROOT);
                self.followed.insert(harness);
            }
            Effect::Read(ask, ReadCall::Folder(path)) => {
                let answer = ReadAnswer::Folder(FolderRead::Real(path));
                self.queue.push_back(Input::Read(ask, answer));
            }
            // The index's cases keep no print of any session file.
            Effect::Read(ask, ReadCall::Print(_)) => {
                self.queue
                    .push_back(Input::Read(ask, ReadAnswer::Print(None)));
            }
            Effect::CloseClient(_)
            | Effect::Exit
            | Effect::Devices(..)
            // The index's cases call no files, git or machine and follow no root's files.
            | Effect::Git(..)
            | Effect::Read(_, ReadCall::Files(_)
                        | ReadCall::Machine
                        | ReadCall::Harnesses { .. }
                        | ReadCall::HarnessChange(_)
                        | ReadCall::RegistryAgents
                        | ReadCall::Ask(_))
            | Effect::Watch(
                WatchCall::FollowFiles { .. }
                | WatchCall::UnfollowFiles { .. }
                | WatchCall::FollowInstall { .. }
                | WatchCall::UnfollowInstall { .. },
            ) => {}
        }
    }

    fn harness_frame(&mut self, conn: HarnessConn, frame: ToHarness) {
        let id = self.conns[&conn].clone();
        if let Some(input) = self.fault(conn, &id, &frame) {
            return self.queue.push_back(input);
        }
        let (ask, result) = match frame {
            ToHarness::Initialize { ask, .. } => (
                ask,
                json!({ "protocolVersion": 2, "info": { "name": "fake", "version": "0" } }),
            ),
            ToHarness::Request {
                ask,
                method: "session/list",
                params,
            } => {
                *self.lists_asked.entry(id.clone()).or_default() += 1;
                (ask, self.agents[&id].page(&params))
            }
            // A prompt is taken and its turn ends at once (`idle`), after the answer.
            ToHarness::Request {
                ask,
                method: "session/prompt",
                params,
            } => {
                let session = params["sessionId"].as_str().unwrap_or("").to_owned();
                self.agents.get_mut(&id).unwrap().prompted(&session);
                self.answer(
                    conn,
                    &id,
                    ask,
                    json!({ "messageId": format!("m-{session}") }),
                );
                let idle = json!({ "sessionId": session, "update": { "sessionUpdate": "state_update", "state": "idle", "stopReason": "end_turn" } });
                let method = "session/update".to_owned();
                let note = Inbound::Notification {
                    method,
                    params: idle,
                };
                return self.hand(&id, Input::from_harness(conn, note));
            }
            ToHarness::Request { ask, params, .. } => {
                let cwd = params["cwd"].as_str().unwrap_or("/work").to_owned();
                let made = self.agents.get_mut(&id).unwrap().new_unprompted(&cwd);
                (ask, json!({ "sessionId": made, "configOptions": [] }))
            }
            ToHarness::Notify { .. } | ToHarness::Answer { .. } => return,
        };
        self.answer(conn, &id, ask, result);
    }

    /// The harness answers `ask` with `result`.
    fn answer(&mut self, conn: HarnessConn, id: &HarnessId, ask: AskId, result: Value) {
        let answer = Inbound::Answer {
            ask,
            result: Ok(result),
        };
        self.hand(id, Input::from_harness(conn, answer));
    }

    /// What the harness sends reaches the core now, or once released while it is held.
    fn hand(&mut self, id: &HarnessId, input: Input) {
        if self.held.contains(id) {
            self.waiting.push(input);
        } else {
            self.queue.push_back(input);
        }
    }

    /// Our id of a harness session, once the store has made one.
    pub(crate) fn id_of(&self, id: &str, harness_session: &str) -> Option<SessionId> {
        let key = (harness(id), harness_session.to_owned());
        self.store.get(&key).map(|record| record.id.clone())
    }

    /// A harness's answers wait from now until [`Daemon::release`].
    pub(crate) fn hold(&mut self, id: &str) {
        self.held.insert(harness(id));
    }

    pub(crate) fn release(&mut self, id: &str) {
        self.held.remove(&harness(id));
        for input in std::mem::take(&mut self.waiting) {
            self.feed(input);
        }
    }

    /// A client connected with `grant` and initialized.
    pub(crate) fn client(&mut self, grant: DeviceGrant) -> ConnId {
        self.next_conn += 1;
        let conn = ConnId::new(self.next_conn);
        self.feed(Input::Client(conn, ClientEvent::Opened(Box::new(grant))));
        let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "t", "version": "0" } });
        self.request(conn, "initialize", init).unwrap();
        conn
    }

    /// A request and its answer: the result, or the error's code.
    pub(crate) fn request(
        &mut self,
        conn: ConnId,
        method: &str,
        params: Value,
    ) -> Result<Value, i32> {
        self.next_req += 1;
        let req = ReqId::new(self.next_req);
        let frame = Inbound::Request {
            req,
            method: method.to_owned(),
            params,
        };
        self.feed(Input::from_client(conn, frame));
        self.sent
            .iter()
            .find_map(|(to, frame)| {
                let ToClient::Answer { req: of, result } = frame else {
                    return None;
                };
                (*to == conn && *of == req)
                    .then(|| result.clone().map_err(|error| i32::from(error.code)))
            })
            .unwrap_or(Err(0))
    }

    /// The watch of `alpha`'s folder says these names changed.
    pub(crate) fn say(&mut self, names: &[String]) {
        let names = Some(names.to_vec());
        let harness = harness(ALPHA);
        self.feed(Input::Watch(WatchEvent::Names { harness, names }));
    }

    /// The clock moves on, and what came due is due.
    pub(crate) fn tick(&mut self, millis: u64) {
        self.now += millis;
        if self
            .core
            .next_due()
            .is_some_and(|due| due.as_millis() <= self.now)
        {
            self.feed(Input::Due);
        }
    }
}

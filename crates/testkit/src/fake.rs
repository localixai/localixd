//! The fake world: what the shell's adapters would do with each effect, its outcomes held back as
//! inputs still to come and delivered in an order the caller's seed picks. A harness answers
//! `initialize` in v2 and `session/new` with its own session id; the store numbers the daemon's
//! ids `s-1`, `s-2`, …; a stopped harness ends. What clients are sent is written in a [`Log`].

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::frame::{AskId, Inbound, ToClient, ToHarness};
use localixd_contracts::ids::HarnessId;
use localixd_core::{
    ConnId, Effect, Ended, FolderRead, HarnessConn, HarnessEvent, Input, Print, ReadAnswer,
    ReadCall, StoreCall, WatchCall, WatchEvent,
};
use serde_json::{Value, json};

use crate::fake_agent::FakeSessions;
use crate::{Log, Rng};

/// The adapters as the simulation has them.
#[derive(Debug, Default)]
pub struct FakeWorld {
    pending: Vec<Input>,
    running: BTreeSet<HarnessConn>,
    agent: FakeSessions,
    /// Each followed harness's sessions folder.
    followed: BTreeMap<HarnessId, String>,
    /// The roots whose files are followed.
    files_followed: BTreeSet<String>,
    /// The install folders followed.
    installs: BTreeSet<String>,
    /// The harness each process started is of.
    harness_of: BTreeMap<HarnessConn, HarnessId>,
    /// The machine's files by path, as a print read finds them.
    prints: BTreeMap<String, Print>,
    log: Log,
    /// Whether nothing is written in the log (a bench's run, whose log would only grow).
    quiet: bool,
    exited: bool,
}

impl FakeWorld {
    /// A world that writes nothing in its log: what a bench drives, a step at a time for as long
    /// as it measures.
    #[must_use]
    pub fn quiet() -> Self {
        Self {
            quiet: true,
            ..Self::default()
        }
    }

    /// Whether it writes nothing in its log.
    #[must_use]
    pub const fn is_quiet(&self) -> bool {
        self.quiet
    }

    /// What clients were sent so far.
    #[must_use]
    pub const fn log(&self) -> &Log {
        &self.log
    }

    /// The log, kept.
    pub fn log_mut(&mut self) -> &mut Log {
        &mut self.log
    }

    /// Whether the core said exit.
    #[must_use]
    pub const fn exited(&self) -> bool {
        self.exited
    }

    /// The harness processes that run.
    #[must_use]
    pub const fn running(&self) -> &BTreeSet<HarnessConn> {
        &self.running
    }

    /// How many outcomes are still to come.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Carries out one effect: writes it down and holds back what follows from it. `open` are
    /// the client connections open now.
    pub fn apply(&mut self, effect: Effect, open: &BTreeSet<ConnId>) {
        if !self.quiet {
            self.log.trace.push(format!("{effect:?}"));
        }
        match effect {
            Effect::Client(conn, frame) => self.sent_client(conn, frame, open),
            Effect::CloseClient(_) | Effect::Log(_) => {}
            Effect::Spawn(spawn) => {
                let twice = self.harness_of.iter().any(|(conn, harness)| {
                    self.running.contains(conn) && *harness == spawn.harness
                });
                if twice {
                    let said = format!(
                        "{} started beside its running process",
                        spawn.harness.as_str()
                    );
                    self.log.doubled.push(said);
                }
                self.harness_of.insert(spawn.conn, spawn.harness.clone());
                self.running.insert(spawn.conn);
            }
            Effect::Harness(conn, frame) => self.sent_harness(conn, &frame),
            Effect::Stop(conn) => {
                let ended = Ended {
                    code: None,
                    signal: Some(15),
                    stopped: true,
                };
                self.pending
                    .push(Input::Harness(conn, HarnessEvent::Ended(ended)));
            }
            Effect::Store(ask, call) => self.store(ask, call),
            Effect::Read(ask, call) => self.read(ask, call),
            Effect::Git(ask, _) => self.pending.push(crate::fake_machine::git(ask)),
            // The simulation runs no keeper of devices, as `acp --embedded` runs none.
            Effect::Devices(ask, _) => {
                let none = localixd_core::DevicesAnswer::Unavailable(
                    "this daemon keeps no devices: run localixd serve".to_owned(),
                );
                self.pending.push(Input::Devices(ask, none));
            }
            Effect::Watch(WatchCall::Follow { harness, root }) => {
                self.followed.insert(harness, root);
            }
            Effect::Watch(WatchCall::FollowFiles { root }) => {
                self.files_followed.insert(root);
            }
            Effect::Watch(WatchCall::UnfollowFiles { root }) => {
                self.files_followed.remove(&root);
            }
            Effect::Watch(WatchCall::FollowInstall { place }) => {
                self.installs.insert(place);
            }
            Effect::Watch(WatchCall::UnfollowInstall { place }) => {
                self.installs.remove(&place);
            }
            Effect::Exit => self.exited = true,
        }
    }

    /// A read of the fake machine, answered as the simulation's machine would.
    fn read(&mut self, ask: AskId, call: ReadCall) {
        match call {
            // Every folder of the fake machine is one, by the path it was named by.
            ReadCall::Folder(path) => {
                let answer = ReadAnswer::Folder(FolderRead::Real(path));
                self.pending.push(Input::Read(ask, answer));
            }
            ReadCall::Print(path) => {
                let answer = ReadAnswer::Print(self.prints.get(&path).copied());
                self.pending.push(Input::Read(ask, answer));
            }
            // The simulation's machine has no files and no repositories: each call fails as the
            // machine failing would (`fake_machine.rs`); its facts are fixed.
            ReadCall::Files(_) => {
                self.pending.push(crate::fake_machine::files(ask));
            }
            ReadCall::Machine => {
                self.pending.extend(crate::fake_machine::facts(ask));
            }
            ReadCall::Harnesses { .. } => {
                self.pending.push(crate::fake_machine::harnesses(ask));
            }
            // The simulation's machine reaches no registry: a change fails as an offline one
            // would, and the registry cannot be read.
            ReadCall::HarnessChange(_) => {
                self.pending.push(crate::fake_machine::change(ask));
            }
            ReadCall::RegistryAgents => {
                self.pending.push(crate::fake_machine::registry(ask));
            }
            // The simulation's machine runs no harness's program: an ask fails as one that
            // could not start.
            ReadCall::Ask(_) => {
                let failure = localixd_core::AskFailure::NotStarted("no such program".to_owned());
                let answer = ReadAnswer::Asked(Err(failure));
                self.pending.push(Input::Read(ask, answer));
            }
        }
    }

    fn sent_client(&mut self, conn: ConnId, frame: ToClient, open: &BTreeSet<ConnId>) {
        if self.quiet {
            return;
        }
        if !open.contains(&conn) {
            self.log.to_closed.push((conn, format!("{frame:?}")));
        }
        if let ToClient::Notify {
            method: "_ai.localix/sessions/changed",
            params,
        } = &frame
        {
            let cursor = params["cursor"].as_str().unwrap_or("").to_owned();
            self.log.list_cursors.entry(conn).or_default().push(cursor);
        }
        if let ToClient::Answer { req, result } = frame {
            let answer = result.map_err(|error| i32::from(error.code));
            self.log
                .answers
                .entry((conn, req))
                .or_default()
                .push(answer);
        }
    }

    fn sent_harness(&mut self, conn: HarnessConn, frame: &ToHarness) {
        if !self.running.contains(&conn) {
            return;
        }
        let answer = |ask: AskId, result: Value| {
            Input::from_harness(
                conn,
                Inbound::Answer {
                    ask,
                    result: Ok(result),
                },
            )
        };
        match frame {
            ToHarness::Initialize { ask, .. } => {
                self.pending.push(answer(
                    *ask,
                    json!({ "protocolVersion": 2, "info": { "name": "fake", "version": "0" } }),
                ));
            }
            ToHarness::Request {
                ask,
                method: "session/list",
                params,
            } => {
                let page = self.agent.page(params);
                self.pending.push(answer(*ask, page));
            }
            ToHarness::Request {
                ask,
                method: "session/new",
                params,
            } => {
                let id = self
                    .agent
                    .new_session(params["cwd"].as_str().unwrap_or("/work"));
                let made = json!({ "sessionId": id, "configOptions": [] });
                self.pending.push(answer(*ask, made));
            }
            // A session opened again, a turn, a close, an option, a delete: done, nothing more.
            ToHarness::Request { ask, .. } => self.pending.push(answer(*ask, json!({}))),
            ToHarness::Notify { .. } | ToHarness::Answer { .. } => {}
        }
    }

    fn store(&mut self, ask: AskId, call: StoreCall) {
        self.pending
            .push(Input::Store(ask, crate::fake_store::answer(call)));
    }

    /// The fake harness's own sessions, as its files would hold them.
    #[must_use]
    pub const fn agent(&self) -> &FakeSessions {
        &self.agent
    }

    /// The machine's files by path, as a print read finds them: a test writes one by changing
    /// its print.
    pub fn prints_mut(&mut self) -> &mut BTreeMap<String, Print> {
        &mut self.prints
    }

    /// Something done in the harness outside the daemon, as the seed picks; what the watch of
    /// its folder says of it, when the core follows that folder. Each file written prints anew.
    pub fn outside(&mut self, rng: &mut Rng, harness: &HarnessId) -> Option<Input> {
        let names = self.agent.outside(rng);
        let root = self.followed.get(harness)?;
        for name in &names {
            let print = self
                .prints
                .entry(format!("{root}/{name}"))
                .or_insert(Print {
                    dev: 1,
                    ino: 0,
                    size: 0,
                    tail: [0; 32],
                });
            print.size += 1;
            print.tail = [u8::try_from(print.size % 256).unwrap_or(0); 32];
        }
        Some(Input::Watch(WatchEvent::Names {
            harness: harness.clone(),
            names: Some(names),
        }))
    }

    /// A harness upgraded in one of the install folders followed, as the seed picks; none while
    /// none is followed.
    pub fn install(&self, rng: &mut Rng) -> Option<Input> {
        let places: Vec<&String> = self.installs.iter().collect();
        let place = places.get(rng.below(places.len().max(1)))?;
        Some(Input::Watch(WatchEvent::Install {
            place: (*place).clone(),
        }))
    }

    /// Whether the core follows `harness`'s sessions folder.
    #[must_use]
    pub fn follows(&self, harness: &HarnessId) -> bool {
        self.followed.contains_key(harness)
    }

    /// Takes one outcome still to come, the one the seed picks: the interleaving.
    pub fn take(&mut self, rng: &mut Rng) -> Option<Input> {
        if self.pending.is_empty() {
            return None;
        }
        let at = rng.below(self.pending.len());
        let input = self.pending.remove(at);
        if let Input::Harness(conn, HarnessEvent::Ended(_)) = &input {
            self.ended(*conn);
        }
        Some(input)
    }

    /// Takes the oldest outcome still to come (the model's order).
    pub fn take_first(&mut self) -> Option<Input> {
        if self.pending.is_empty() {
            return None;
        }
        let input = self.pending.remove(0);
        if let Input::Harness(conn, HarnessEvent::Ended(_)) = &input {
            self.ended(*conn);
        }
        Some(input)
    }

    /// A running harness the seed picks ends on its own: what it would still have answered, and
    /// a stop's end already on its way, never come.
    pub fn crash(&mut self, rng: &mut Rng) -> Option<Input> {
        let running: Vec<HarnessConn> = self.running.iter().copied().collect();
        let conn = *running.get(rng.below(running.len()))?;
        self.ended(conn);
        let ended = Ended {
            code: Some(1),
            signal: None,
            stopped: false,
        };
        Some(Input::Harness(conn, HarnessEvent::Ended(ended)))
    }

    fn ended(&mut self, conn: HarnessConn) {
        self.running.remove(&conn);
        self.harness_of.remove(&conn);
        self.pending
            .retain(|input| !matches!(input, Input::Harness(of, _) if *of == conn));
    }
}

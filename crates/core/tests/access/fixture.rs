//! A core with two harnesses (`alpha`, the default, and `beta`) and clients of any grant: what a
//! test sends, and what the core sent each client, kept until the test reads it. A harness
//! answers `initialize` at once and nothing else, so a call the gate lets through stops in its
//! harness. A folder read is answered at once, as this machine's links say (none but those a test
//! places with [`Daemon::link`]).

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::SessionRecord;
use localixd_contracts::time::Now;
use std::collections::BTreeMap;

use localixd_core::access::{ACCESS_ASK, Settings};
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, Input, ReadAnswer, ReadCall, StoreAnswer, StoreCall,
};
use serde_json::{Value, json};

use crate::links::Links;

/// The core and what it sent.
pub(crate) struct Daemon {
    core: Core,
    now: u64,
    next_conn: u64,
    next_req: u64,
    sent: Vec<Effect>,
    spawned: usize,
    work: String,
    links: Links,
}

impl Daemon {
    pub(crate) fn new() -> Self {
        Self::with(Settings::default())
    }

    /// A daemon whose access starts from `access`.
    pub(crate) fn with(access: Settings) -> Self {
        let core = Core::new(Boot {
            version: "0.1.0".to_owned(),
            harnesses: vec![
                crate::grants::harness("alpha"),
                crate::grants::harness("beta"),
            ],
            default_harness: Some(HarnessId::try_from("alpha".to_owned()).unwrap()),
            harness_idle_ms: localixd_core::harnesses::IDLE_MS,
            seed: 1,
            wall_ms: 1_764_288_000_000,
            access,
            facts: BTreeMap::new(),
            learn_in: None,
            limits: BTreeMap::new(),
            rules: BTreeMap::new(),
        });
        Self {
            core,
            now: 1,
            next_conn: 0,
            next_req: 0,
            sent: Vec::new(),
            spawned: 0,
            work: "/home/me/work".to_owned(),
            links: Links::default(),
        }
    }

    /// Places a link at `from` that points to `to` ([`Links::place`]).
    pub(crate) fn link(&mut self, from: &str, to: &str) {
        self.links.place(from, to);
    }

    /// The folder sessions work in.
    pub(crate) fn work(&self) -> String {
        self.work.clone()
    }

    /// Feeds one input; a harness's `initialize` is answered at once.
    pub(crate) fn feed(&mut self, input: Input) {
        let effects: Vec<Effect> = self.core.on(Now::from_millis(self.now), input).collect();
        for effect in effects {
            if let Effect::Harness(conn, ToHarness::Initialize { ask, .. }) = effect {
                let ready =
                    json!({ "protocolVersion": 2, "info": { "name": "f", "version": "0" } });
                let answer = Inbound::Answer {
                    ask,
                    result: Ok(ready),
                };
                self.feed(Input::from_harness(conn, answer));
            } else if let Effect::Read(ask, ReadCall::Folder(path)) = &effect {
                let answer = ReadAnswer::Folder(self.links.real(path));
                self.feed(Input::Read(*ask, answer));
            } else if matches!(effect, Effect::Spawn(_)) {
                self.spawned += 1;
            } else {
                self.sent.push(effect);
            }
        }
    }

    /// `access.toml` changed: these devices are let in, with these grants.
    pub(crate) fn regrant(&mut self, grants: Vec<DeviceGrant>) {
        self.feed(Input::Grants(grants));
    }

    /// Whether the core closed `conn`, taken.
    pub(crate) fn closed(&mut self, conn: ConnId) -> bool {
        let at = self
            .sent
            .iter()
            .position(|effect| matches!(effect, Effect::CloseClient(of) if *of == conn));
        at.map(|at| self.sent.remove(at)).is_some()
    }

    /// A client of `grant`, opened and initialized, advertising the extension.
    pub(crate) fn client(&mut self, grant: DeviceGrant) -> ConnId {
        let ours = json!({ "_meta": localixd_contracts::meta::advertisement() });
        self.client_with(grant, &ours)
    }

    /// A client of `grant`, opened and initialized with `capabilities`.
    pub(crate) fn client_with(&mut self, grant: DeviceGrant, capabilities: &Value) -> ConnId {
        self.next_conn += 1;
        let conn = ConnId::new(self.next_conn);
        self.feed(Input::Client(conn, ClientEvent::Opened(Box::new(grant))));
        let info = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": { "name": "t", "version": "0" } });
        let req = self.send(conn, "initialize", info);
        self.answers(conn, req);
        conn
    }

    pub(crate) fn send(&mut self, conn: ConnId, method: &str, params: Value) -> ReqId {
        self.next_req += 1;
        let req = ReqId::new(self.next_req);
        let frame = Inbound::Request {
            req,
            method: method.to_owned(),
            params,
        };
        self.feed(Input::from_client(conn, frame));
        req
    }

    fn new_params(cwd: &str, harness: Option<&str>) -> Value {
        let mut params = json!({ "cwd": cwd, "mcpServers": [] });
        if let Some(harness) = harness {
            params["_meta"] = json!({ "ai.localix/harness": { "id": harness } });
        }
        params
    }

    pub(crate) fn send_new(&mut self, conn: ConnId, cwd: &str, harness: Option<&str>) -> ReqId {
        let params = Self::new_params(cwd, harness);
        self.send(conn, "session/new", params)
    }

    /// `session/new` in `cwd`: the error it was answered with, or `Ok` once the gate let it
    /// through.
    pub(crate) fn new_session(
        &mut self,
        conn: ConnId,
        cwd: &str,
        harness: Option<&str>,
    ) -> Result<Value, Value> {
        let req = self.send_new(conn, cwd, harness);
        self.outcome(conn, req)
    }

    /// `session/new` in the work folder with `extra` params.
    pub(crate) fn new_session_with(&mut self, conn: ConnId, extra: &Value) -> Result<Value, Value> {
        let mut params = Self::new_params(&self.work(), None);
        for (key, value) in extra.as_object().unwrap() {
            params[key] = value.clone();
        }
        let req = self.send(conn, "session/new", params);
        self.outcome(conn, req)
    }

    /// The answers `conn` got to `req`, taken.
    pub(crate) fn answers(&mut self, conn: ConnId, req: ReqId) -> Vec<Result<Value, Error>> {
        let mut found = Vec::new();
        self.sent.retain(|effect| {
            if let Effect::Client(to, ToClient::Answer { req: of, result }) = effect
                && *to == conn
                && *of == req
            {
                found.push(result.clone());
                return false;
            }
            true
        });
        found
    }

    /// How `req` ended: its error as JSON, or `Ok` when it was let through to its family (no
    /// answer yet, or the family's).
    #[expect(
        clippy::panic_in_result_fn,
        reason = "a request answered twice is the test's failure, not an outcome"
    )]
    pub(crate) fn outcome(&mut self, conn: ConnId, req: ReqId) -> Result<Value, Value> {
        let answers = self.answers(conn, req);
        single(&answers).unwrap_or_else(|| panic!("answered more than once: {answers:?}"))
    }

    /// The access asks `conn` was sent, taken: their numbers and params.
    pub(crate) fn asks_to(&mut self, conn: ConnId) -> Vec<(AskId, Value)> {
        let mut found = Vec::new();
        self.sent.retain(|effect| {
            if let Effect::Client(
                to,
                ToClient::Ask {
                    ask,
                    method,
                    params,
                },
            ) = effect
                && *to == conn
                && *method == ACCESS_ASK
            {
                found.push((*ask, params.clone()));
                return false;
            }
            true
        });
        found
    }

    /// The asks withdrawn from `conn`, taken.
    pub(crate) fn withdrawn(&mut self, conn: ConnId) -> Vec<AskId> {
        let mut found = Vec::new();
        self.sent.retain(|effect| {
            if let Effect::Client(to, ToClient::Withdraw(ask)) = effect
                && *to == conn
            {
                found.push(*ask);
                return false;
            }
            true
        });
        found
    }

    pub(crate) fn answer_ask(&mut self, conn: ConnId, ask: AskId, answer: &str) {
        self.answer_raw(conn, ask, Ok(json!({ "answer": answer })));
    }

    pub(crate) fn answer_raw(&mut self, conn: ConnId, ask: AskId, result: Result<Value, Error>) {
        self.feed(Input::from_client(conn, Inbound::Answer { ask, result }));
    }

    /// Lets `millis` pass, and whatever came due.
    pub(crate) fn wait(&mut self, millis: u64) {
        self.now += millis;
        if self
            .core
            .next_due()
            .is_some_and(|due| due <= Now::from_millis(self.now))
        {
            self.feed(Input::Due);
        }
    }

    pub(crate) fn close(&mut self, conn: ConnId) {
        self.feed(Input::from_client(conn, Inbound::Closed));
    }

    /// Answers the store's read of `id` with a record of that folder and harness.
    pub(crate) fn store_record(&mut self, id: &str, cwd: &str, harness: &str) {
        let at = self.sent.iter().position(
            |effect| matches!(effect, Effect::Store(_, StoreCall::Get(of)) if of.as_str() == id),
        );
        let Some(Effect::Store(ask, _)) = at.map(|at| self.sent.remove(at)) else {
            panic!("the store was not asked for {id}");
        };
        let record = SessionRecord {
            id: SessionId::new(id.to_owned()),
            harness: HarnessId::try_from(harness.to_owned()).unwrap(),
            harness_session: "h-old".to_owned(),
            cwd: cwd.to_owned(),
            title: None,
            kept: true,
        };
        self.feed(Input::Store(ask, StoreAnswer::Record(Some(record))));
    }

    /// How many harness processes were started.
    pub(crate) fn spawned(&self) -> usize {
        self.spawned
    }
}

/// The only answer, as JSON (`Ok(null)` for none yet); more than one is a request answered
/// twice, which the caller fails on.
fn single(answers: &[Result<Value, Error>]) -> Option<Result<Value, Value>> {
    match answers {
        [] => Some(Ok(Value::Null)),
        [answer] => Some(
            answer
                .clone()
                .map_err(|error| serde_json::to_value(error).unwrap_or_default()),
        ),
        _ => None,
    }
}

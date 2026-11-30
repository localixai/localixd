//! The rig's fake store, and how a test reads what a client was sent.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::frame::{Inbound, ReqId};
use localixd_contracts::ids::SessionId;
use localixd_contracts::store::SessionRecord;
use localixd_core::{ClientEvent, ConnId, Input, StoreAnswer, StoreCall};
use serde_json::{Value, json};

use crate::rig::{Asked, Got, NO_ANSWER, Rig};

impl Rig {
    pub(crate) fn store(&mut self, call: StoreCall) -> StoreAnswer {
        match call {
            StoreCall::IdFor {
                harness,
                harness_session,
                cwd,
            } => {
                if let Some(record) = self
                    .records
                    .values()
                    .find(|record| record.harness_session == harness_session)
                {
                    return StoreAnswer::Id(record.id.clone());
                }
                self.store_ids += 1;
                let id = SessionId::new(format!("s-{}", self.store_ids));
                let record = SessionRecord {
                    id: id.clone(),
                    harness,
                    harness_session,
                    cwd,
                    title: None,
                    kept: false,
                };
                self.records.insert(id.as_str().to_owned(), record);
                StoreAnswer::Id(id)
            }
            StoreCall::Get(id) => StoreAnswer::Record(self.records.get(id.as_str()).cloned()),
            StoreCall::Find { .. } => StoreAnswer::Found(None),
            StoreCall::Facts(_) => StoreAnswer::Facts(Box::default()),
            StoreCall::Remove(id) => {
                self.records.remove(id.as_str());
                StoreAnswer::Done
            }
            StoreCall::Records(_) => StoreAnswer::Records(Vec::new()),
            StoreCall::Rebind {
                id,
                harness,
                harness_session,
            } => {
                if let Some(record) = self.records.get_mut(id.as_str()) {
                    record.harness = harness;
                    record.harness_session = harness_session;
                    record.kept = false;
                }
                StoreAnswer::Done
            }
            StoreCall::SaveFacts { harness, change } => {
                let facts = self.facts.entry(harness).or_default();
                if change.options.is_some() {
                    facts.options = change.options;
                }
                if change.options_at.is_some() {
                    facts.options_at = change.options_at;
                }
                if change.no_options.is_some() {
                    facts.no_options = change.no_options;
                }
                if change.commands.is_some() {
                    facts.commands = change.commands;
                }
                StoreAnswer::Done
            }
            StoreCall::Keep(id) => {
                if let Some(record) = self.records.get_mut(id.as_str()) {
                    record.kept = true;
                }
                StoreAnswer::Done
            }
            StoreCall::Rename { id, title } => {
                if let Some(record) = self.records.get_mut(id.as_str()) {
                    record.title = Some(title);
                }
                StoreAnswer::Done
            }
        }
    }

    /// The daemon started again on the same folder: a new core over the same store (its records
    /// and the facts saved), no client connected and no harness running.
    pub(crate) fn restarted(self) -> Self {
        let mut again = Self::booted(self.harnesses, self.facts);
        again.records = self.records;
        again.store_ids = self.store_ids;
        again
    }

    /// The harness refuses a request with `code` and `message`.
    pub(crate) fn refuse(&mut self, asked: &Asked, code: i32, message: &str) {
        let error = localixd_contracts::acp::Error::new(code, message.to_owned());
        self.feed(Input::from_harness(
            asked.conn,
            Inbound::Answer {
                ask: asked.ask,
                result: Err(error),
            },
        ));
    }

    /// The harness sends a `session/update` of its session `theirs`.
    pub(crate) fn update(&mut self, theirs: &str, update: &Value) {
        let conn = self.harness.unwrap();
        let params = json!({ "sessionId": theirs, "update": update });
        self.feed(Input::from_harness(
            conn,
            Inbound::Notification {
                method: "session/update".into(),
                params,
            },
        ));
    }

    /// The store answers every call it held, in order, and holds no more.
    pub(crate) fn release_store(&mut self) {
        for (ask, call) in self.store_held.take().unwrap_or_default() {
            let answer = self.store(call);
            self.feed(Input::Store(ask, answer));
        }
    }

    /// Takes what a client was sent so far.
    pub(crate) fn drain(&mut self, conn: ConnId) -> Vec<Got> {
        self.got.remove(&conn).unwrap_or_default()
    }

    /// The answer to `req` among what a client was sent.
    pub(crate) fn answer_to(got: &[Got], req: ReqId) -> Result<Value, i32> {
        let found = got.iter().find_map(|got| {
            if let Got::Answer(of, result) = got
                && *of == req
            {
                return Some(result.clone());
            }
            None
        });
        // No answer reads as an error no daemon sends, which no test expects.
        found.unwrap_or(Err(NO_ANSWER))
    }

    /// The session updates a client was sent, in order.
    pub(crate) fn updates(got: &[Got]) -> Vec<Value> {
        got.iter()
            .filter_map(|got| {
                if let Got::Note("session/update", note) = got {
                    return Some(note.clone());
                }
                None
            })
            .collect()
    }

    /// A client connects as the owner and says `initialize`, taking these questions beyond
    /// permissions (`capabilities.elicitation`).
    pub(crate) fn client_taking(&mut self, elicitation: &Value) -> ConnId {
        self.conns += 1;
        let conn = ConnId::new(self.conns);
        self.feed(Input::Client(
            conn,
            ClientEvent::Opened(Box::new(DeviceGrant::owner())),
        ));
        let capabilities = json!({ "elicitation": elicitation, "_meta": localixd_contracts::meta::advertisement() });
        let info = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": { "name": "t", "version": "0" } });
        self.request(conn, "initialize", info);
        self.got.remove(&conn);
        conn
    }

    /// The harness says `method` (a notification other than an update).
    pub(crate) fn harness_notify(&mut self, method: &str, params: Value) {
        let conn = self.harness.unwrap();
        self.feed(Input::from_harness(
            conn,
            Inbound::Notification {
                method: method.to_owned(),
                params,
            },
        ));
    }

    /// The harness asks a request of the daemon.
    pub(crate) fn harness_request(&mut self, req: u64, method: &str, params: Value) {
        let conn = self.harness.unwrap();
        self.feed(Input::from_harness(
            conn,
            Inbound::Request {
                req: ReqId::new(req),
                method: method.into(),
                params,
            },
        ));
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

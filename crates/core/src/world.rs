//! What a machine is lent for one step: the moment, the effects it adds, the requests in flight
//! and what each waits for, the due moments, the events for the other machines, and the parts
//! every family reads (the connections and their grants, the harness pool). A machine acts only
//! through these calls; each makes the [`Effect`]s it stands for, so a family never builds a
//! frame's envelope or numbers a request itself.

use std::collections::{BTreeMap, VecDeque};

use localixd_contracts::access::{AccessChanged, DeviceGrant};
use localixd_contracts::acp::Error;
use localixd_contracts::ext::notifications::{AccessChangedNote, Notify};
use localixd_contracts::frame::{AskId, ReqId, ToClient, ToHarness};
use localixd_contracts::meta::METHOD_PREFIX;
use localixd_contracts::time::{Now, Timestamp};
use serde::Serialize;
use serde_json::Value;

use crate::access::boundary;
use crate::clock::Deadlines;
use crate::effect::{Effect, Level, Log, StoreCall};
use crate::harnesses::Pool;
use crate::ids::Ids;
use crate::io::{GitCall, ReadCall, WatchCall};
use crate::machine::{Due, Event, Waiting};
use crate::peers::{Peer, Peers};
use crate::{ConnId, HarnessConn};

/// Where a request in flight went, so the end of that peer fails it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dest {
    Client(ConnId),
    Harness(HarnessConn),
    Store,
    /// The shell's bounded reads of this machine (`Effect::Read`).
    Machine,
}

/// A request in flight.
#[derive(Debug)]
pub(crate) struct Asked {
    pub(crate) waiting: Waiting,
    pub(crate) to: Dest,
}

/// The shared part of the core, lent to one machine at a time.
#[derive(Debug)]
pub struct World {
    pub(crate) now: Now,
    pub(crate) out: Vec<Effect>,
    pub(crate) deadlines: Deadlines<Due>,
    pub(crate) asks: BTreeMap<AskId, Asked>,
    next_ask: u64,
    pub(crate) events: VecDeque<Event>,
    /// Requests in flight to a process let go this step, each with what it fails with: the core
    /// routes each to what waits for it after the step (`Core::on`).
    pub(crate) failing: Vec<(Waiting, Error)>,
    pub(crate) peers: Peers,
    pub(crate) pool: Pool,
    pub(crate) ids: Ids,
    pub(crate) version: String,
    /// The wall clock at [`Now`] zero, in milliseconds since the Unix epoch (`Boot::wall_ms`).
    wall_ms: u64,
}

impl World {
    pub(crate) fn new(version: String, pool: Pool, seed: u64, wall_ms: u64) -> Self {
        Self {
            now: Now::default(),
            out: Vec::with_capacity(64),
            deadlines: Deadlines::default(),
            asks: BTreeMap::new(),
            next_ask: 1,
            events: VecDeque::new(),
            failing: Vec::new(),
            peers: Peers::default(),
            pool,
            ids: Ids::new(seed),
            version,
            wall_ms,
        }
    }

    /// The moment of this step.
    #[must_use]
    pub const fn now(&self) -> Now {
        self.now
    }

    /// The moment of this step on the wall clock, as the wire writes one (`updatedAt`): the one
    /// wall clock every machine uses, `Boot::wall_ms` plus [`World::now`]; none past the year
    /// 9999.
    #[must_use]
    pub fn wall(&self) -> Option<Timestamp> {
        Timestamp::from_unix_millis(self.wall_ms.saturating_add(self.now.as_millis()))
    }

    /// The same moment as [`World::wall`], in milliseconds since the Unix epoch: what
    /// `ai.localix/at` carries on every numbered session update.
    #[must_use]
    pub const fn wall_millis(&self) -> u64 {
        self.wall_ms.saturating_add(self.now.as_millis())
    }

    /// The moment the daemon started on the wall clock (`Boot::wall_ms`, the core's moment zero);
    /// none past the year 9999.
    #[must_use]
    pub fn started_at(&self) -> Option<Timestamp> {
        Timestamp::from_unix_millis(self.wall_ms)
    }

    /// The daemon's version, as `initialize` says it.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The client connections and their grants.
    #[must_use]
    pub const fn peers(&self) -> &Peers {
        &self.peers
    }

    /// The harnesses and their processes.
    #[must_use]
    pub const fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The next of the run's seeded random numbers (stream epochs, short ids): the shell seeds
    /// it from the system's entropy, a simulation from its seed (V2).
    pub fn random(&mut self) -> u64 {
        self.ids.next()
    }

    /// Answers a client's request; nothing is sent to a connection closed meanwhile (a harness
    /// that answers after its client left).
    pub fn answer(&mut self, conn: ConnId, req: ReqId, result: Result<Value, Error>) {
        if self.peers.get(conn).is_some() {
            self.out
                .push(Effect::Client(conn, ToClient::Answer { req, result }));
        }
    }

    /// Answers a client's request with `value`, or with `-32603` and a log line when it does not
    /// serialize (a bug of ours, never the client's).
    pub fn answer_with(&mut self, conn: ConnId, req: ReqId, value: &impl Serialize) {
        let result = self.serialized(value);
        self.answer(conn, req, result);
    }

    /// `value` as JSON, or the internal error (logged) when it does not serialize.
    pub(crate) fn serialized(&mut self, value: &impl Serialize) -> Result<Value, Error> {
        serde_json::to_value(value).map_err(|error| {
            self.log(Log::new(Level::Warn, "core.unserializable").with("error", error));
            Error::internal_error()
        })
    }

    /// Sends a client a notification, if its connection is open and may hear it: one of the
    /// extension's (`_ai.localix/*`) only when the client advertised the extension at
    /// `initialize` ([`Peer::speaks_extension`]). ACP: "Implementations MUST NOT infer peer
    /// support from their own schema selection, generated types, or local feature flags"
    /// (<https://agentclientprotocol.com/protocol/v2/draft/extensibility>), so a plain client is
    /// sent plain ACP alone. Every notification of every family passes here, so the rule holds in
    /// this one place.
    pub fn notify(&mut self, conn: ConnId, method: &'static str, params: Value) {
        if self.peers.get(conn).is_some_and(|peer| hears(peer, method)) {
            self.out
                .push(Effect::Client(conn, ToClient::Notify { method, params }));
        }
    }

    /// Asks a client; its answer reaches the family `waiting` names. A family asks a client one
    /// of the extension's requests only when [`Peer::speaks_extension`] (the access desk does).
    pub fn ask_client(
        &mut self,
        conn: ConnId,
        method: &'static str,
        params: Value,
        waiting: Waiting,
    ) -> AskId {
        let ask = self.ask(waiting, Dest::Client(conn));
        self.out.push(Effect::Client(
            conn,
            ToClient::Ask {
                ask,
                method,
                params,
            },
        ));
        ask
    }

    /// Takes back a request sent to a client (another answered first); its wait is dropped.
    pub fn withdraw(&mut self, conn: ConnId, ask: AskId) {
        if self.asks.remove(&ask).is_some() {
            self.out.push(Effect::Client(conn, ToClient::Withdraw(ask)));
        }
    }

    /// Answers a harness's request.
    pub fn answer_harness(&mut self, conn: HarnessConn, req: ReqId, result: Result<Value, Error>) {
        self.send_harness(conn, ToHarness::Answer { req, result });
    }

    /// The one way a frame reaches a harness: through the `_meta` cut (D4), so no key of ours or
    /// a client's but the spec's trace keys reaches it, whichever family sent the frame.
    pub(crate) fn send_harness(&mut self, conn: HarnessConn, frame: ToHarness) {
        self.out
            .push(Effect::Harness(conn, boundary::to_harness(frame)));
    }

    /// Calls the store; its answer reaches the family `waiting` names.
    pub fn store(&mut self, call: StoreCall, waiting: Waiting) -> AskId {
        let ask = self.ask(waiting, Dest::Store);
        self.out.push(Effect::Store(ask, call));
        ask
    }

    /// Reads this machine (a folder's real path, the files calls); the answer reaches `waiting`.
    pub fn read(&mut self, call: ReadCall, waiting: Waiting) -> AskId {
        let ask = self.ask(waiting, Dest::Machine);
        self.out.push(Effect::Read(ask, call));
        ask
    }

    /// Asks git about a folder's repository (the git calls); the answer reaches `waiting`.
    pub fn git(&mut self, call: GitCall, waiting: Waiting) -> AskId {
        let ask = self.ask(waiting, Dest::Machine);
        self.out.push(Effect::Git(ask, call));
        ask
    }

    /// Keeps `due` due at `at` (in place of when it was due before).
    pub fn arm(&mut self, at: Now, due: Due) {
        self.deadlines.arm(at, due);
    }

    /// Forgets `due`; whether it was due.
    pub fn disarm(&mut self, due: &Due) -> bool {
        self.deadlines.disarm(due)
    }

    /// Replaces an open connection's grant (access, when `access.toml` changed or a desk
    /// decided); later requests are gated by it. A grant that changed is told to the connection
    /// whole (`_ai.localix/access/changed`, S1), so a client offers nothing it no longer may do.
    pub fn regrant(&mut self, conn: ConnId, grant: DeviceGrant) {
        if self
            .peers
            .get(conn)
            .is_none_or(|peer| *peer.grant() == grant)
        {
            return;
        }
        let told = self.serialized(&AccessChanged {
            access: grant.clone(),
        });
        self.peers.regrant(conn, grant);
        if let Ok(params) = told {
            self.notify(conn, AccessChangedNote::NAME, params);
        }
    }

    /// Opens or closes a watch (the session index's outside changes).
    pub fn watch(&mut self, call: WatchCall) {
        self.out.push(Effect::Watch(call));
    }

    /// Raises an event for every machine, delivered after this step.
    pub fn emit(&mut self, event: Event) {
        self.events.push_back(event);
    }

    /// Writes a log line.
    pub fn log(&mut self, log: Log) {
        self.out.push(Effect::Log(log));
    }

    /// Numbers a request to `to` and keeps what it waits for.
    pub(crate) fn ask(&mut self, waiting: Waiting, to: Dest) -> AskId {
        let ask = AskId::new(self.next_ask);
        self.next_ask = self.next_ask.saturating_add(1);
        self.asks.insert(ask, Asked { waiting, to });
        ask
    }

    /// Takes the requests in flight to `to`, in the order they were sent: that peer is gone.
    pub(crate) fn asks_to(&mut self, to: Dest) -> Vec<(AskId, Waiting)> {
        let gone: Vec<AskId> = self
            .asks
            .iter()
            .filter_map(|(ask, asked)| (asked.to == to).then_some(*ask))
            .collect();
        gone.into_iter()
            .filter_map(|ask| self.asks.remove(&ask).map(|asked| (ask, asked.waiting)))
            .collect()
    }
}

/// Whether `peer` may be sent `method`: standard ACP always; the extension's only when it
/// advertised the extension.
fn hears(peer: &Peer, method: &str) -> bool {
    !method.starts_with(METHOD_PREFIX) || peer.speaks_extension()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world with a plain client (1) and one that advertised the extension (2).
    fn world() -> World {
        let mut world = World::new("0".to_owned(), Pool::new(Vec::new(), None), 1, 0);
        for (conn, speaks) in [(1, crate::Speaks::Plain), (2, crate::Speaks::Extension)] {
            world.peers.open(ConnId::new(conn), DeviceGrant::owner());
            world.peers.initialized(ConnId::new(conn), speaks);
        }
        world
    }

    fn told(world: &World) -> Vec<(ConnId, &'static str)> {
        world
            .out
            .iter()
            .filter_map(|effect| {
                let Effect::Client(conn, ToClient::Notify { method, .. }) = effect else {
                    return None;
                };
                Some((*conn, *method))
            })
            .collect()
    }

    /// A plain client is sent standard notifications alone; one that advertised the extension is
    /// sent ours too (ACP v2 extensibility: no peer support is inferred).
    #[test]
    fn only_a_client_that_advertised_the_extension_is_sent_its_notifications() {
        let mut world = world();
        for conn in [1, 2] {
            world.notify(ConnId::new(conn), "session/update", Value::Null);
            world.notify(
                ConnId::new(conn),
                "_ai.localix/sessions/changed",
                Value::Null,
            );
        }
        assert_eq!(
            told(&world),
            [
                (ConnId::new(1), "session/update"),
                (ConnId::new(2), "session/update"),
                (ConnId::new(2), "_ai.localix/sessions/changed"),
            ]
        );
    }

    /// A grant that changed is told whole to a client that advertised the extension, once; the
    /// same grant again is not told, and a plain client is never sent it (S1).
    #[test]
    fn a_changed_grant_is_told_to_its_connection_once() {
        let mut world = world();
        let mut viewer = DeviceGrant::owner();
        viewer.decisions = viewer.decisions.with(
            localixd_contracts::access::Capability::SessionsPrompt,
            localixd_contracts::access::Decision::Deny,
        );
        for _ in 0..2 {
            for conn in [1, 2] {
                world.regrant(ConnId::new(conn), viewer.clone());
            }
        }
        world.regrant(ConnId::new(3), viewer.clone());
        assert_eq!(
            told(&world),
            [(ConnId::new(2), "_ai.localix/access/changed")]
        );
        let sent = world.out.iter().find_map(|effect| {
            if let Effect::Client(_, ToClient::Notify { params, .. }) = effect {
                return Some(params.clone());
            }
            None
        });
        let back: AccessChanged = serde_json::from_value(sent.unwrap()).unwrap();
        assert_eq!(back.access, viewer);
        assert_eq!(world.peers.get(ConnId::new(1)).unwrap().grant(), &viewer);
    }
}

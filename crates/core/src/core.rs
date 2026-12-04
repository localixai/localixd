//! The core's one state machine: [`Core::on`] routes each input to the machine it is for, through
//! the access gate for a client's request, delivers what the machines raised to every machine,
//! and hands back the effects in order.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::acp::Error;
use localixd_contracts::frame::AskId;
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Now;

use crate::access::{self, Access, Gate, HoldId};
use crate::auth::Auth;
use crate::files::Files;
use crate::git::Git;
use crate::host::Host;
use crate::index::Index;
use crate::input::{ClientEvent, Input};
use crate::io::WatchEvent;
use crate::machine::{Caller, Due, Event, Machine, Reply, Waiting};
use crate::protocol::Protocol;
use crate::route::{Call, Note};
use crate::sessions::Sessions;
use crate::usage::Usage;
use crate::world::{Dest, World};
use crate::{Boot, ConnId, Effect, Level, Log, Peer, harnesses};

mod harness_events;

/// The daemon's state, and the one place it changes.
#[derive(Debug)]
pub struct Core {
    world: World,
    protocol: Protocol,
    sessions: Sessions,
    index: Index,
    access: Access,
    files: Files,
    git: Git,
    host: Host,
    auth: Auth,
    usage: Usage,
    held: BTreeMap<HoldId, (Caller, Call)>,
    /// [`Input::Retire`] was heard: the daemon shuts down once no turn is in flight (D6).
    retiring: bool,
    exited: bool,
}

impl Core {
    /// A core with nothing open.
    #[must_use]
    pub fn new(boot: Boot) -> Self {
        let sessions = Sessions::remembering(&boot.facts)
            .learning_in(boot.learn_in)
            .following(&boot.harnesses)
            .ruled(boot.rules);
        let pool =
            harnesses::Pool::new(boot.harnesses, boot.default_harness).idling(boot.harness_idle_ms);
        Self {
            world: World::new(boot.version, pool, boot.seed, boot.wall_ms),
            protocol: Protocol,
            sessions,
            index: Index::default(),
            access: Access::new(boot.access.clone()),
            files: Files::default(),
            git: Git,
            host: Host::new(boot.access.home.clone()),
            auth: Auth,
            usage: Usage::new(boot.limits).remembering(&boot.facts),
            held: BTreeMap::new(),
            retiring: false,
            exited: false,
        }
    }

    /// Takes one input at `now` and gives what follows from it, in order. The buffer is the
    /// core's own and reused (mem-reuse-collections): take every effect before the next input.
    pub fn on(&mut self, now: Now, input: Input) -> std::vec::Drain<'_, Effect> {
        self.world.now = self.world.now.max(now);
        self.step(input);
        self.settle_events();
        // A retiring daemon ends once the step left no turn in flight; never twice.
        if self.retiring && !self.world.shutting_down() && !self.sessions.turning() {
            self.world.shut_down();
            self.settle_events();
        }
        // After the step and all it raised: each ready harness nothing holds gets its idle stop.
        let sessions = &self.sessions;
        self.world.settle_idle(|harness| sessions.holds(harness));
        // And the harnesses' checks and install folders, as the step left the pool and peers.
        self.host.settle(&mut self.world);
        if self.world.ended() && !self.exited {
            self.exited = true;
            self.world.out.push(Effect::Exit);
        }
        self.world.out.drain(..)
    }

    /// Delivers every event the step raised to every machine, failing first what was asked of a
    /// process let go.
    fn settle_events(&mut self) {
        loop {
            // What was asked of a process let go this step fails before the events are told.
            let failing = std::mem::take(&mut self.world.failing);
            for (waiting, error) in failing {
                self.route_reply(waiting, Reply::Rpc(Err(error)));
            }
            let Some(event) = self.world.events.pop_front() else {
                if self.world.failing.is_empty() {
                    break;
                }
                continue;
            };
            self.deliver(&event);
        }
    }

    /// The next moment something is due, for the shell's one timer; none, no timer.
    #[must_use]
    pub fn next_due(&self) -> Option<Now> {
        self.world.deadlines.next()
    }

    /// The shared part, to read (tests, the simulation's invariants).
    #[must_use]
    pub const fn world(&self) -> &World {
        &self.world
    }

    /// The sessions, to read.
    #[must_use]
    pub const fn sessions(&self) -> &Sessions {
        &self.sessions
    }

    fn step(&mut self, input: Input) {
        match input {
            Input::Client(conn, event) => self.client(conn, event),
            Input::Harness(conn, event) => self.harness(conn, event),
            Input::Store(ask, answer) => self.reply(ask, Reply::Store(answer)),
            Input::Read(ask, answer) => self.reply(ask, Reply::Read(answer)),
            Input::Git(ask, answer) => self.reply(ask, Reply::Git(answer)),
            Input::Watch(WatchEvent::Files(change)) => self.files.watched(&mut self.world, &change),
            Input::Watch(WatchEvent::Install { place }) => self.host.installed(&place),
            Input::Started { path } => self.host.started(path),
            Input::Preparing(preparing) => self.host.preparing(&mut self.world, preparing),
            Input::Watch(event) => {
                self.sessions.watched(&mut self.world, &event);
                self.index.watched(&mut self.world, event);
            }
            Input::Grants(grants) => self.regranted(&grants),
            Input::Due => {
                while let Some(due) = self.world.deadlines.take_due(self.world.now) {
                    self.due(due);
                }
            }
            Input::Shutdown => self.world.shut_down(),
            Input::Retire => {
                self.world.log(
                    Log::new(Level::Info, "daemon.retiring")
                        .with("turning", self.sessions.turning()),
                );
                self.retiring = true;
            }
            // Only an `Effect::Devices` is answered so, and its ask waits on access alone.
            Input::Devices(ask, answer) => {
                if let Some(asked) = self.world.asks.remove(&ask)
                    && let Waiting::Access(access::Waiting::Devices(waiting)) = asked.waiting
                {
                    Access::devices_back(&mut self.world, waiting, answer);
                }
            }
        }
    }

    /// Each open connection takes its device's new grant; a device not let in any more is closed
    /// (`Effect::CloseClient`) and left at once, as when it leaves.
    fn regranted(&mut self, grants: &[DeviceGrant]) {
        self.world
            .log(Log::new(Level::Info, "access.grants").with("devices", grants.len()));
        let open: Vec<(ConnId, DeviceId)> = self
            .world
            .peers
            .iter()
            .map(|(conn, peer)| (conn, peer.grant().device.clone()))
            .collect();
        for (conn, device) in open {
            if let Some(grant) = grants.iter().find(|grant| grant.device == device) {
                self.world.regrant(conn, grant.clone());
                continue;
            }
            let revoked = Log::new(Level::Info, "access.revoked").with("device", device.as_str());
            self.world.log(revoked);
            self.world.out.push(Effect::CloseClient(conn));
            self.client(conn, ClientEvent::Closed);
        }
    }

    fn client(&mut self, conn: ConnId, event: ClientEvent) {
        match event {
            ClientEvent::Opened(grant) => self.world.peers.open(conn, *grant),
            ClientEvent::Request { req, call } => match call {
                Ok(call) => self.call(Caller { conn, req }, call),
                Err(error) => self.world.answer(conn, req, Err(error)),
            },
            ClientEvent::Notified(Ok(note)) => match note {
                Note::Sessions(note) => self.sessions.note(&mut self.world, conn, note),
            },
            ClientEvent::Notified(Err(error)) => self.unparsed("client", &error),
            ClientEvent::Ignored => {}
            ClientEvent::Answered { ask, result } => {
                if self
                    .world
                    .asks
                    .get(&ask)
                    .is_some_and(|asked| asked.to == Dest::Client(conn))
                {
                    self.reply(ask, Reply::Rpc(result));
                }
            }
            ClientEvent::Closed => {
                if !self.world.peers.close(conn) {
                    return;
                }
                for (_, waiting) in self.world.asks_to(Dest::Client(conn)) {
                    self.route_reply(waiting, Reply::Rpc(Err(gone("the client"))));
                }
                self.protocol.closed(&mut self.world, conn);
                self.sessions.closed(&mut self.world, conn);
                self.index.closed(&mut self.world, conn);
                self.access.closed(&mut self.world, conn);
                self.files.closed(&mut self.world, conn);
                self.git.closed(&mut self.world, conn);
                self.host.closed(&mut self.world, conn);
                self.usage.closed(&mut self.world, conn);
            }
        }
    }

    /// A client's request: `initialize` first, then the gate, then its family.
    fn call(&mut self, from: Caller, call: Call) {
        let initialized = self
            .world
            .peers
            .get(from.conn)
            .is_some_and(Peer::initialized);
        if !initialized && !matches!(call, Call::Protocol(_)) {
            let error = Error::invalid_request().data("initialize first");
            return self.world.answer(from.conn, from.req, Err(error));
        }
        match self.access.gate(&mut self.world, from, &call) {
            Gate::Pass => self.dispatch(from, call),
            Gate::Refuse(error) => self.world.answer(from.conn, from.req, Err(error)),
            Gate::Hold(hold) => {
                self.held.insert(hold, (from, call));
            }
        }
    }

    fn dispatch(&mut self, from: Caller, call: Call) {
        match call {
            Call::Protocol(call) => self.protocol.call(&mut self.world, from, call),
            Call::Sessions(call) => self.sessions.call(&mut self.world, from, call),
            Call::Index(call) => self.index.call(&mut self.world, from, call),
            Call::Access(call) => self.access.call(&mut self.world, from, call),
            Call::Files(call) => self.files.call(&mut self.world, from, call),
            Call::Git(call) => self.git.call(&mut self.world, from, call),
            Call::Host(call) => self.host.call(&mut self.world, from, call),
            Call::Usage(call) => self.usage.call(&mut self.world, from, call),
            Call::Auth(call) => self.auth.call(&mut self.world, from, call),
        }
    }

    fn reply(&mut self, ask: AskId, reply: Reply) {
        if let Some(asked) = self.world.asks.remove(&ask) {
            self.route_reply(asked.waiting, reply);
        }
    }

    fn route_reply(&mut self, waiting: Waiting, reply: Reply) {
        match waiting {
            Waiting::Pool(harnesses::Waiting::Initialize(conn)) => match reply {
                Reply::Rpc(result) => self.world.initialized(conn, result),
                Reply::Store(_) | Reply::Read(_) | Reply::Git(_) => {}
            },
            Waiting::Sessions(waiting) => self.sessions.answered(&mut self.world, waiting, reply),
            Waiting::Index(waiting) => self.index.answered(&mut self.world, waiting, reply),
            Waiting::Access(waiting) => self.access.answered(&mut self.world, waiting, reply),
            Waiting::Files(waiting) => self.files.answered(&mut self.world, waiting, reply),
            Waiting::Git(waiting) => self.git.answered(&mut self.world, waiting, reply),
            Waiting::Host(waiting) => self.host.answered(&mut self.world, waiting, reply),
            Waiting::Auth(waiting) => self.auth.answered(&mut self.world, waiting, reply),
            Waiting::Usage(waiting) => self.usage.answered(&mut self.world, waiting, reply),
        }
    }

    fn due(&mut self, due: Due) {
        match due {
            Due::Pool(harnesses::Due::Idle(conn)) => self.world.idle_due(conn),
            Due::Sessions(due) => self.sessions.due(&mut self.world, due),
            Due::Index(due) => self.index.due(&mut self.world, due),
            Due::Access(due) => self.access.due(&mut self.world, due),
            Due::Usage(due) => self.usage.due(&mut self.world, due),
        }
    }

    /// One event to the core (a held call released) and then to every machine.
    fn deliver(&mut self, event: &Event) {
        if let Event::Access(access::Event::Released { hold, verdict }) = event
            && let Some((from, call)) = self.held.remove(hold)
        {
            match verdict {
                Ok(()) => self.dispatch(from, call),
                Err(error) => self.world.answer(from.conn, from.req, Err(error.clone())),
            }
        }
        self.protocol.event(&mut self.world, event);
        self.sessions.event(&mut self.world, event);
        self.index.event(&mut self.world, event);
        self.access.event(&mut self.world, event);
        self.host.event(&mut self.world, event);
    }

    fn unparsed(&mut self, from: &'static str, error: &Error) {
        self.world.log(
            Log::new(Level::Warn, "core.notification_unparsed")
                .with("from", from)
                .with("code", i32::from(error.code)),
        );
    }
}

/// The error a request in flight is failed with when its peer is gone.
fn gone(peer: &str) -> Error {
    Error::internal_error().data(format!("{peer} is gone"))
}

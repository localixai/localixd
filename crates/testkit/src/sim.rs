//! A seeded run of the core alone (V2): clients that open, initialize, make sessions, send what
//! no family serves and leave; harnesses that answer late or crash; a clock that moves on; all
//! in an order one seed picks. The same seed gives the same run, every input and effect.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::frame::{Inbound, ReqId};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use localixd_core::{ClientEvent, ConnId, Core, Input};
use serde_json::{Value, json};

use crate::boot::unreachable_id;
use crate::{FakeWorld, Log, Rng, boot};

mod sessions;

/// What a client does, one step of a run. A connection is named by its place among the open
/// ones, taken modulo their number, so every step means something whatever ran before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// A client connects.
    Open,
    /// A client leaves.
    Close(usize),
    /// A client says `initialize`.
    Initialize(usize),
    /// A client asks `session/new`.
    New(usize),
    /// A client asks a method no family serves.
    Unknown(usize),
    /// A client says `initialize` with params that do not parse.
    Malformed(usize),
    /// One outcome still to come arrives (the seed picks which).
    Deliver,
    /// A running harness ends on its own.
    Crash,
    /// The clock moves on this many milliseconds, and what came due is due.
    Tick(u16),
    /// A client asks `session/list`.
    List(usize),
    /// The harness's own command line makes, continues or deletes a session, and the watch of
    /// its folder says so when the core follows it.
    Outside,
    /// A client opens a session the daemon made (`sim/sessions.rs`).
    Resume(usize),
    /// A client prompts a session the daemon made.
    Prompt(usize),
    /// A running harness says something in one of its sessions.
    Speak,
    /// The clock moves past a harness's idle stop (`harnesses::IDLE_MS`), and what came due is
    /// due: a harness nothing holds is stopped, and started again on its next use.
    Idle,
    /// A client asks a folder's files (`_ai.localix/files/list`); the fake machine has none.
    Files(usize),
    /// A client asks a folder's repository (`_ai.localix/git/status`); the fake has none.
    Git(usize),
    /// A client asks the machine's facts, or every harness (`_ai.localix/machine/info`,
    /// `_ai.localix/harnesses/list`).
    Machine(usize),
    /// A client asks for the harnesses checked again (`_ai.localix/harnesses/refresh`); the fake
    /// machine finds one more than the boot's.
    Refresh(usize),
    /// A harness is upgraded in an install folder the core follows, and the watch says so.
    Install,
}

/// A client connection as the simulation drives it: the next number of its requests.
#[derive(Debug, Clone, Copy)]
pub struct Client {
    next: u64,
}

/// The boot as the fake machine has it: each harness installed by its absolute path.
fn installed(mut boot: localixd_core::Boot) -> localixd_core::Boot {
    boot.harnesses = crate::fake_machine::installed(boot.harnesses);
    boot
}

/// A run in progress.
#[derive(Debug)]
pub struct Run {
    core: Core,
    world: FakeWorld,
    rng: Rng,
    now: u64,
    open: BTreeSet<ConnId>,
    clients: BTreeMap<ConnId, Client>,
    conns: u64,
}

impl Run {
    /// A run of `seed`, nothing open.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            core: Core::new(installed(boot(seed))),
            world: FakeWorld::default(),
            rng: Rng::new(seed),
            now: 0,
            open: BTreeSet::new(),
            clients: BTreeMap::new(),
            conns: 0,
        }
    }

    /// A run of `seed` that keeps no log, for a bench: nothing grows with the steps it takes but
    /// what the core itself keeps.
    #[must_use]
    pub fn quiet(seed: u64) -> Self {
        Self {
            world: FakeWorld::quiet(),
            ..Self::new(seed)
        }
    }

    /// What clients were sent, and the trace.
    #[must_use]
    pub const fn log(&self) -> &Log {
        self.world.log()
    }

    /// The connections open now.
    #[must_use]
    pub const fn open(&self) -> &BTreeSet<ConnId> {
        &self.open
    }

    /// The core, to read.
    #[must_use]
    pub const fn core(&self) -> &Core {
        &self.core
    }

    /// The fake world, to read.
    #[must_use]
    pub const fn world(&self) -> &FakeWorld {
        &self.world
    }

    /// Hands the core one input now, and the world every effect.
    pub fn feed(&mut self, input: Input) {
        if !self.world.is_quiet() {
            let line = format!("@{} {input:?}", self.now);
            self.world.log_mut().trace.push(line);
        }
        let effects: Vec<_> = self.core.on(Now::from_millis(self.now), input).collect();
        for effect in effects {
            self.world.apply(effect, &self.open);
        }
    }

    fn conn(&self, at: usize) -> Option<ConnId> {
        let open: Vec<ConnId> = self.open.iter().copied().collect();
        open.get(at % open.len().max(1)).copied()
    }

    fn request(&mut self, at: usize, method: &str, params: Value) {
        let Some(conn) = self.conn(at) else { return };
        let Some(client) = self.clients.get_mut(&conn) else {
            return;
        };
        let req = ReqId::new(client.next);
        client.next += 1;
        if !self.world.is_quiet() {
            let asked = &mut self.world.log_mut().asked;
            asked.insert((conn, req), method.to_owned());
        }
        let frame = Inbound::Request {
            req,
            method: method.to_owned(),
            params,
        };
        self.feed(Input::from_client(conn, frame));
    }

    /// One step.
    pub fn apply(&mut self, op: Op) {
        let initialize = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "sim", "version": "0" } });
        match op {
            Op::Open => {
                self.conns += 1;
                let conn = ConnId::new(self.conns);
                self.open.insert(conn);
                self.clients.insert(conn, Client { next: 1 });
                self.feed(Input::Client(
                    conn,
                    ClientEvent::Opened(Box::new(DeviceGrant::owner())),
                ));
            }
            Op::Close(at) => {
                if let Some(conn) = self.conn(at) {
                    self.open.remove(&conn);
                    self.feed(Input::from_client(conn, Inbound::Closed));
                }
            }
            Op::Initialize(at) => self.request(at, "initialize", initialize),
            Op::New(at) => self.request(
                at,
                "session/new",
                json!({ "cwd": "/work", "mcpServers": [] }),
            ),
            Op::Unknown(at) => self.request(at, "_ai.localix/nothing", json!({})),
            Op::Malformed(at) => {
                self.request(at, "initialize", json!({ "protocolVersion": "two" }));
            }
            Op::Deliver => {
                if let Some(input) = self.world.take(&mut self.rng) {
                    self.feed(input);
                }
            }
            Op::Crash => {
                if let Some(input) = self.world.crash(&mut self.rng) {
                    self.feed(input);
                }
            }
            Op::List(at) => self.request(at, "session/list", json!({})),
            Op::Outside => {
                let fake =
                    HarnessId::try_from("fake".to_owned()).unwrap_or_else(|_| unreachable_id());
                if let Some(input) = self.world.outside(&mut self.rng, &fake) {
                    self.feed(input);
                }
            }
            Op::Resume(at) => self.resume(at),
            Op::Prompt(at) => self.prompt(at),
            Op::Speak => self.speak(),
            Op::Idle => {
                self.now += localixd_core::harnesses::IDLE_MS;
                if self
                    .core
                    .next_due()
                    .is_some_and(|due| due.as_millis() <= self.now)
                {
                    self.feed(Input::Due);
                }
            }
            Op::Files(at) => self.request(at, "_ai.localix/files/list", json!({ "root": "/work" })),
            Op::Git(at) => self.request(at, "_ai.localix/git/status", json!({ "root": "/work" })),
            Op::Machine(at) if at % 2 == 0 => {
                self.request(at, "_ai.localix/machine/info", json!({}));
            }
            Op::Machine(at) => self.request(at, "_ai.localix/harnesses/list", json!({})),
            Op::Refresh(at) => self.request(at, "_ai.localix/harnesses/refresh", json!({})),
            Op::Install => self.install(),
            Op::Tick(millis) => {
                self.now += u64::from(millis);
                if self
                    .core
                    .next_due()
                    .is_some_and(|due| due.as_millis() <= self.now)
                {
                    self.feed(Input::Due);
                }
            }
        }
    }

    /// A harness upgraded in an install folder the core follows, as the seed picks.
    fn install(&mut self) {
        if let Some(input) = self.world.install(&mut self.rng) {
            self.feed(input);
        }
    }

    /// Delivers every outcome still to come, in the order the seed picks.
    pub fn settle(&mut self) {
        while let Some(input) = self.world.take(&mut self.rng) {
            self.feed(input);
        }
    }

    /// Delivers every outcome still to come, oldest first (the model's order).
    pub fn settle_in_order(&mut self) {
        while let Some(input) = self.world.take_first() {
            self.feed(input);
        }
    }

    /// Ends the daemon: everything settles, then shutdown, then everything settles again.
    pub fn shut_down(&mut self) {
        self.settle();
        self.feed(Input::Shutdown);
        self.settle();
    }

    /// The next step the seed picks.
    pub fn pick(&mut self) -> Op {
        let at = self.rng.below(4);
        match self.rng.below(25) {
            0..=1 => Op::Open,
            2 => Op::Close(at),
            3..=4 => Op::Initialize(at),
            5..=7 => Op::New(at),
            8 => Op::Unknown(at),
            9 => Op::Malformed(at),
            10..=13 => Op::Deliver,
            // Half as often as the rest: the pool refuses a harness that ends three times in a
            // minute (`harnesses::CRASHES`), and a run should mostly reach what it does between.
            14 if self.rng.below(2) == 0 => Op::Crash,
            15 => Op::List(at),
            16 => Op::Outside,
            17 if self.rng.below(2) == 0 => Op::Refresh(at),
            17 => Op::Install,
            18 => Op::Resume(at),
            19 => Op::Prompt(at),
            20 => Op::Speak,
            21 => Op::Idle,
            22 => Op::Files(at),
            23 => Op::Git(at),
            24 => Op::Machine(at),
            _ => Op::Tick(u16::try_from(self.rng.below(5000)).unwrap_or(0)),
        }
    }
}

/// A whole seeded run: `steps` picked steps, then the daemon ended. Its invariants are
/// [`Log::check`]'s, and the core said exit with no harness left running.
#[must_use]
pub fn simulate(seed: u64, steps: usize) -> Run {
    let mut run = Run::new(seed);
    for _ in 0..steps {
        let op = run.pick();
        run.apply(op);
    }
    run.shut_down();
    run
}

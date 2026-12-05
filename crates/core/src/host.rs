//! What the daemon says of this machine and its harnesses: `_ai.localix/machine/info` (the
//! machine's facts as the shell reads them anew at each ask, with the daemon's version, start and
//! uptime) and `_ai.localix/harnesses/list` (every harness with what decided its state), and
//! `_ai.localix/harnesses/refresh` (every harness checked against the machine again, on the ask,
//! never on a timer). A harness found speaking another ACP version, or a refresh that changed some,
//! is told to every client as `_ai.localix/harnesses/changed`, each its device's harnesses only.
//!
//! One check runs at a time: the refreshes asked while it runs share the next one, made once it
//! has ended, as it may have read the machine before what they were asked for was there.

use localixd_contracts::ext::Bare;
use localixd_contracts::ext::harnesses::{HarnessDetail, HarnessesChanged, HarnessesListResult};
use localixd_contracts::ext::machine::{DaemonInfo, MachineInfoResult};
use localixd_contracts::ext::manage::{HarnessesAddParams, HarnessesRemoveParams};
use localixd_contracts::ext::notifications::{HarnessesChangedNote, Notify};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::wire::Count;
use serde_json::Value;

use crate::access::touches::{Touched, Touches};
use crate::files::given;
use crate::io::{HarnessChange, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::route::{Family, Parsed, params};
use crate::{ConnId, HarnessConn, World, harnesses};

mod check;
mod installs;
mod manage;
mod preparing;

#[cfg(test)]
mod tests;

/// A client's request of what the daemon runs on.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// `_ai.localix/machine/info`.
    MachineInfo(Bare),
    /// `_ai.localix/harnesses/list`.
    HarnessesList(Bare),
    /// `_ai.localix/harnesses/refresh`.
    HarnessesRefresh(Bare),
    /// `_ai.localix/harnesses/available`.
    HarnessesAvailable(Bare),
    /// `_ai.localix/harnesses/add`.
    HarnessesAdd(HarnessesAddParams),
    /// `_ai.localix/harnesses/remove`.
    HarnessesRemove(HarnessesRemoveParams),
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        let given = self::given(given);
        Parsed::Mine(match method {
            "_ai.localix/machine/info" => params(given).map(Self::MachineInfo),
            "_ai.localix/harnesses/list" => params(given).map(Self::HarnessesList),
            "_ai.localix/harnesses/refresh" => params(given).map(Self::HarnessesRefresh),
            "_ai.localix/harnesses/available" => params(given).map(Self::HarnessesAvailable),
            "_ai.localix/harnesses/add" => params(given).map(Self::HarnessesAdd),
            "_ai.localix/harnesses/remove" => params(given).map(Self::HarnessesRemove),
            _ => return Parsed::Other(given),
        })
    }

    fn method(&self) -> &'static str {
        match self {
            Self::MachineInfo(_) => "_ai.localix/machine/info",
            Self::HarnessesList(_) => "_ai.localix/harnesses/list",
            Self::HarnessesRefresh(_) => "_ai.localix/harnesses/refresh",
            Self::HarnessesAvailable(_) => "_ai.localix/harnesses/available",
            Self::HarnessesAdd(_) => "_ai.localix/harnesses/add",
            Self::HarnessesRemove(_) => "_ai.localix/harnesses/remove",
        }
    }
}

/// None names anything the gate reads: a refresh needs `sessions.start` of the device alone, a
/// change and the registry's agents `daemon.update`.
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        match self {
            Self::MachineInfo(_)
            | Self::HarnessesList(_)
            | Self::HarnessesRefresh(_)
            | Self::HarnessesAvailable(_)
            | Self::HarnessesAdd(_)
            | Self::HarnessesRemove(_) => Touched::NOTHING,
        }
    }
}

/// What the host family waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// The machine's facts, for a caller.
    Info(Caller),
    /// The harnesses checked again, for the refreshes of the check in flight.
    Refresh,
    /// The registry's agents, for a caller.
    Available(Caller),
    /// The change in flight made, or not.
    Change,
}

/// The host family's machine: the checks of the harnesses (asked by a client, or by a change
/// heard in a folder a harness is installed in) and the install folders followed.
#[derive(Debug, Default)]
pub struct Host {
    /// The check in flight; `None` while none runs.
    checking: Option<check::Check>,
    /// The check due once it ends: whoever asked meanwhile shares it.
    next: Option<check::Check>,
    /// The daemon's own folder: a harness installed there (`localixd harness add`) is not
    /// watched, as the daemon writes there itself.
    own: Option<String>,
    /// The install folders followed now (`installs`).
    places: std::collections::BTreeSet<String>,
    /// The daemon's `PATH` folders: followed with the install folders while a client listens.
    path: std::collections::BTreeSet<String>,
    /// Where the shell's warm-up stands (`preparing`): while it runs, and after it while a step
    /// failed.
    preparing: Option<localixd_contracts::ext::harnesses::HarnessesPreparing>,
    /// The changes clients asked for, each waiting its turn among the checks (`manage`).
    changes: std::collections::VecDeque<(Caller, HarnessChange)>,
    /// The change in flight; `None` while none runs.
    changing: Option<(Caller, HarnessChange)>,
}

impl Host {
    /// The family of the daemon whose own folder is `own` (its real path).
    #[must_use]
    pub fn new(own: Option<String>) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }
}

/// Every harness with what decided its state, in the order `initialize` lists them, as the
/// device of `conn` is told it (a terminal sign-in's command only to one that may sign the
/// harness in, S1; to no one on a connection gone).
fn details(world: &World, conn: ConnId) -> Vec<HarnessDetail> {
    let pool = world.pool();
    let grant = world.peers().get(conn).map(crate::peers::Peer::grant);
    (pool.entries().iter())
        .map(|entry| {
            let mut detail = entry.detail();
            detail.auth_methods = pool.auth_methods(&entry.summary.id).map(<[_]>::to_vec);
            harnesses::for_device(detail, grant)
        })
        .collect()
}

/// `_ai.localix/harnesses/changed` to every client that said `initialize`, each its device's
/// harnesses only, when any of `changed` is one of them.
fn tell(world: &mut World, changed: &[HarnessId]) {
    let told: Vec<(ConnId, HarnessesChanged)> = world
        .peers()
        .iter()
        .filter(|(_, peer)| peer.initialized())
        .filter_map(|(conn, peer)| {
            let all = details(world, conn);
            let grant = peer.grant();
            let mine = |id: &HarnessId| grant.harnesses.as_ref().is_none_or(|own| own.contains(id));
            let changed: Vec<HarnessId> = changed.iter().filter(|id| mine(id)).cloned().collect();
            let harnesses = all
                .iter()
                .filter(|h| mine(&h.summary.id))
                .cloned()
                .collect();
            (!changed.is_empty()).then_some((conn, HarnessesChanged { harnesses, changed }))
        })
        .collect();
    for (conn, params) in told {
        if let Ok(params) = world.serialized(&params) {
            world.notify(conn, HarnessesChangedNote::NAME, params);
        }
    }
}

/// The answer to `_ai.localix/machine/info`: the machine's facts and the daemon's own.
fn info(world: &mut World, reply: Reply) -> Result<Value, localixd_contracts::acp::Error> {
    let Reply::Read(ReadAnswer::Machine(facts)) = reply else {
        return Err(localixd_contracts::acp::Error::internal_error().data("no machine facts"));
    };
    let started_at = world
        .started_at()
        .ok_or_else(localixd_contracts::acp::Error::internal_error)?;
    let uptime = Count::new(world.now().as_millis() / 1000)
        .map_err(|_out_of_range| localixd_contracts::acp::Error::internal_error())?;
    let facts = *facts;
    let result = MachineInfoResult {
        os: facts.os,
        os_name: facts.os_name,
        kernel: facts.kernel,
        arch: facts.arch,
        name: facts.name,
        hostname: facts.hostname,
        cpus: facts.cpus,
        memory: facts.memory,
        daemon: DaemonInfo {
            version: world.version().to_owned(),
            started_at,
            uptime_seconds: uptime,
        },
        meta: None,
    };
    world.serialized(&result)
}

impl Machine for Host {
    type Call = Call;
    type Note = machine::Unfilled;
    type Waiting = Waiting;
    type Due = machine::Unfilled;
    type HarnessCall = machine::Unfilled;
    type HarnessNote = machine::Unfilled;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        match call {
            Call::MachineInfo(_) => {
                world.read(
                    ReadCall::Machine,
                    machine::Waiting::Host(Waiting::Info(from)),
                );
            }
            Call::HarnessesRefresh(_) => self.refresh(from),
            Call::HarnessesAvailable(_) => Self::available(world, from),
            Call::HarnessesAdd(asked) => {
                let change = match asked.command {
                    Some(command) => HarnessChange::Define {
                        id: asked.id,
                        command,
                        force: asked.force,
                    },
                    None => HarnessChange::Add {
                        id: asked.id,
                        force: asked.force,
                    },
                };
                self.ask_change(from, change);
            }
            Call::HarnessesRemove(asked) => {
                self.ask_change(from, HarnessChange::Remove { id: asked.id });
            }
            Call::HarnessesList(_) => {
                let preparing = self.preparing_for(world, from.conn);
                let result = HarnessesListResult {
                    harnesses: details(world, from.conn),
                    preparing,
                    meta: None,
                };
                world.answer_with(from.conn, from.req, &result);
            }
        }
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, _note: machine::Unfilled) {}

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _: machine::Unfilled) {}

    fn harness_note(&mut self, _world: &mut World, _conn: HarnessConn, _: machine::Unfilled) {}

    fn answered(&mut self, world: &mut World, waiting: Waiting, reply: Reply) {
        match waiting {
            Waiting::Info(from) => {
                let answer = info(world, reply);
                world.answer(from.conn, from.req, answer);
            }
            Waiting::Refresh => self.checked(world, reply),
            Waiting::Available(from) => manage::listed(world, from, reply),
            Waiting::Change => self.changed(world, reply),
        }
    }

    fn due(&mut self, _world: &mut World, _due: machine::Unfilled) {}

    fn event(&mut self, world: &mut World, event: &machine::Event) {
        if let machine::Event::Pool(
            harnesses::Event::Unsupported(harness) | harnesses::Event::SignIn(harness),
        ) = event
        {
            tell(world, std::slice::from_ref(harness));
        } else if let machine::Event::Pool(harnesses::Event::NotStarted(_)) = event {
            // It may have been uninstalled or broken: the machine is checked again, as for a change
            // heard where it is installed.
            self.heard();
        }
    }

    fn closed(&mut self, _world: &mut World, _conn: ConnId) {}
}

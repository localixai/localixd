//! Access: the gate every client request passes before its family runs (S1), the asks put to the
//! devices that manage devices while a call is pending ([`desk`]), the `_meta` boundary between
//! clients and harnesses (D4, [`boundary`]), the daemon's own folder (no session in it), and the
//! bound on pending calls (S6). A device's grant is read anew at every call, so a grant replaced
//! through [`World::regrant`] counts at once.
//!
//! The gate ([`Access::gate`]) reads a call's method row (`contracts::protocol`) and what the call
//! touches ([`touches::Touches`]), and says pass, refuse, or hold: a call that names a session
//! access does not know waits for the store's record of it, one that names a folder waits for
//! the folder's real path (S2: a link is decided by where it points), and one whose grant says
//! ask waits for a manager's answer. A pending call ends in [`Event::Released`], which the core turns into the
//! family's run or the refusal.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use localixd_contracts::access::{
    ASK_TIMEOUT_SECONDS, AskTarget, Capability, RefusalReason, normal,
};
use localixd_contracts::acp::Error;
use localixd_contracts::ids::SessionId;
use localixd_contracts::protocol::{AGENT_ACCESS_V2, EXTENSION_ACCESS, MethodAccess, Target, row};

use crate::machine::{self, Caller};
use crate::{ConnId, ReadCall, StoreCall, World, route};

mod address;
pub mod boundary;
mod desk;
pub mod devices;
mod gate;
mod machine_impl;
pub mod touches;

pub use address::reaches_this_machine;
pub use desk::{ACCESS_ASK, HELD_PER_CONNECTION};
use desk::{Held, Stage, Step};
pub use gate::{Need, Reach, decision_for, needs_of, reaches_here, refusal};
use touches::Touches as _;

/// A client's request of access and devices: `_ai.localix/devices/*` ([`devices`]).
pub use devices::Call;

/// A call the gate holds, by access's own number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HoldId(u64);

impl HoldId {
    /// Access's number for a pending call.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }
}

/// What the gate says of one request.
#[derive(Debug, PartialEq)]
pub enum Gate {
    /// Its family may run it now.
    Pass,
    /// It is answered with this error, and nothing runs.
    Refuse(Error),
    /// It waits; access raises [`Event::Released`] when it may run or is refused.
    Hold(HoldId),
}

/// What access waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// A manager's answer to `_ai.localix/access/ask` for a pending call.
    Asked {
        /// The pending call.
        hold: HoldId,
        /// The manager asked.
        conn: ConnId,
    },
    /// The store's record of the session a pending call names.
    Looked(HoldId),
    /// The real path of the folder a pending call names.
    Real(HoldId),
    /// The devices' keeper's answer to a devices call.
    Devices(devices::Waiting),
}

/// What access keeps due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Due {
    /// The moment a pending call's ask is given up on.
    Ask(HoldId),
}

/// What access tells the core and the other machines.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A pending call may run (`Ok`) or is answered with the error.
    Released {
        /// The pending call.
        hold: HoldId,
        /// Whether it runs.
        verdict: Result<(), Error>,
    },
}

/// What access starts from, as the shell read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The daemon's own folder by its real path: no session starts or works in it.
    pub home: Option<String>,
    /// How long an asked call waits for a manager (`access.toml`'s `ask_timeout_seconds`).
    pub ask_timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            home: None,
            ask_timeout: Duration::from_secs(u64::from(ASK_TIMEOUT_SECONDS)),
        }
    }
}

/// Access's machine.
#[derive(Debug)]
pub struct Access {
    home: Option<String>,
    ask_timeout: Duration,
    /// The folder and harness of each session the daemon made or looked up.
    places: BTreeMap<SessionId, AskTarget>,
    /// Capabilities a manager allowed for the rest of a connection.
    allowed: BTreeMap<ConnId, BTreeSet<Capability>>,
    held: BTreeMap<HoldId, Held>,
    next_hold: u64,
}

impl Default for Access {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Access {
    /// Access as `settings` say.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        let Settings { home, ask_timeout } = settings;
        Self {
            home: home.as_deref().and_then(normal),
            ask_timeout,
            places: BTreeMap::new(),
            allowed: BTreeMap::new(),
            held: BTreeMap::new(),
            next_hold: 0,
        }
    }

    /// How many calls wait now.
    #[must_use]
    pub fn holding(&self) -> usize {
        self.held.len()
    }

    /// Decides whether `call` from `from` runs: by its method's row, what it touches, and the
    /// connection's grant now.
    pub fn gate(&mut self, world: &mut World, from: Caller, call: &route::Call) -> Gate {
        let method = call.method();
        let Some(needed) = row(AGENT_ACCESS_V2, method).or_else(|| row(EXTENSION_ACCESS, method))
        else {
            // Every method a family claims has a row (`tests/route.rs`); one without is a bug of
            // ours, refused rather than let through.
            return Gate::Refuse(
                Error::internal_error().data(format!("no access row for {method}")),
            );
        };
        if world.peers().get(from.conn).is_none() {
            return Gate::Refuse(refusal(RefusalReason::Revoked, None));
        }
        let MethodAccess::Needs(capability, target) = needed else {
            return Gate::Pass;
        };
        let touched = call.touches();
        let pool = world.pool();
        let reach = Reach::of(&touched, |asked| match asked {
            Some(asked) => pool
                .entries()
                .iter()
                .find(|entry| entry.summary.id.as_str() == asked)
                .map(|entry| entry.summary.id.clone()),
            None => pool.default_harness().cloned(),
        });
        if self.full(from.conn) {
            return Gate::Refuse(
                Error::internal_error()
                    .data("too many calls of this connection wait for the owner's answer"),
            );
        }
        self.next_hold = self.next_hold.saturating_add(1);
        let hold = HoldId::new(self.next_hold);
        let pending = Held {
            from,
            method,
            stage: Stage::Looking {
                capability,
                target,
                reach,
            },
        };
        match self.look(world, hold, pending) {
            Some(Ok(())) => Gate::Pass,
            Some(Err(error)) => Gate::Refuse(error),
            None => Gate::Hold(hold),
        }
    }

    /// A call whose needs are not known yet: known once the session it names is, asked of the
    /// store when access does not know it.
    fn look(&mut self, world: &mut World, hold: HoldId, pending: Held) -> Step {
        let Stage::Looking {
            capability,
            target,
            reach,
        } = &pending.stage
        else {
            return self.advance(world, hold, pending);
        };
        let names_session = matches!(target, Target::Session | Target::Open | Target::Option);
        let place = reach.session.as_ref().and_then(|id| self.places.get(id));
        if names_session
            && place.is_none()
            && let Some(id) = &reach.session
        {
            let waiting = machine::Waiting::Access(Waiting::Looked(hold));
            world.store(StoreCall::Get(id.clone()), waiting);
            self.held.insert(hold, pending);
            return None;
        }
        if let Some(folder) = reach.unread(*target) {
            let read = ReadCall::Folder(folder.to_owned());
            world.read(read, machine::Waiting::Access(Waiting::Real(hold)));
            self.held.insert(hold, pending);
            return None;
        }
        let needs = match needs_of(*capability, *target, reach, place, self.home.as_deref()) {
            Ok(needs) => needs,
            Err(error) => return Some(Err(error)),
        };
        let pending = Held {
            stage: Stage::Asking {
                needs,
                next: 0,
                offered: BTreeMap::new(),
            },
            ..pending
        };
        self.advance(world, hold, pending)
    }

    /// Raises how a pending call went on, once it has.
    fn release(world: &mut World, hold: HoldId, step: Step) {
        if let Some(verdict) = step {
            world.emit(machine::Event::Access(Event::Released { hold, verdict }));
        }
    }
}

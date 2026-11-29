//! Each harness's plan usage as the daemon holds it: what each harness last said of its windows,
//! and who watches. A person never sees money or token counts: a window is a percent and a reset
//! time (the repository's P1).
//!
//! Nothing is read: a harness tells its usage itself, in the `_meta` of its `session/update`s
//! and of its answers, where its definition's `limits` ([`Limits`], carried in
//! [`Boot::limits`](crate::Boot)) say. The boundary hands that `_meta` over as it came, before
//! the cut (D4: read, never passed on), and [`Usage::said`] takes the one window it speaks of. A
//! harness without `limits` reads `unavailable`, `not-supported`.
//!
//! Nothing is asked on a period (E5): what moves a figure is a harness's word. The one due moment
//! per harness is its windows' nearest reset, armed only while a client watches: past it, the
//! figure is `stale` and the watchers are told.

mod board;
mod limits;
mod resets;
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests;
mod view;

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ext::Bare;
use localixd_contracts::ids::HarnessId;
use serde_json::{Value, json};

pub use limits::{Limits, Named, Path, Resets, ResetsIn, UsedOf};

use self::board::Entry;
use crate::access::touches::{Touched, Touches};
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::route::{Family, Parsed, params};
use crate::{ConnId, HarnessConn, World};

/// A client's request of usage.
#[derive(Debug, PartialEq, Eq)]
pub enum Call {
    /// `_ai.localix/usage/list`.
    List,
    /// `_ai.localix/usage/refresh`.
    Refresh,
    /// `_ai.localix/usage/watch`.
    Watch,
    /// `_ai.localix/usage/unwatch`.
    Unwatch,
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        let bare = |given, call: Self| Parsed::Mine(params::<Bare>(given).map(|_| call));
        match method {
            "_ai.localix/usage/list" => bare(given, Self::List),
            "_ai.localix/usage/refresh" => bare(given, Self::Refresh),
            "_ai.localix/usage/watch" => bare(given, Self::Watch),
            "_ai.localix/usage/unwatch" => bare(given, Self::Unwatch),
            _ => Parsed::Other(given),
        }
    }

    fn method(&self) -> &'static str {
        match self {
            Self::List => "_ai.localix/usage/list",
            Self::Refresh => "_ai.localix/usage/refresh",
            Self::Watch => "_ai.localix/usage/watch",
            Self::Unwatch => "_ai.localix/usage/unwatch",
        }
    }
}

/// Usage names nothing the gate reads: `usage.read` is the device's, and which harnesses it may
/// see is filtered here, as `session/list` filters its rows.
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        match self {
            Self::List | Self::Refresh | Self::Watch | Self::Unwatch => Touched::NOTHING,
        }
    }
}

/// Usage asks nothing of anyone, so nothing waits for it.
pub type Waiting = machine::Unfilled;

/// What usage keeps due, each harness by its place among the pool's entries, fixed at boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Due {
    /// The nearest reset of one of the harness's windows: the figure says nothing after it.
    Reset(u32),
}

/// The usage machine.
#[derive(Debug, Default)]
pub struct Usage {
    limits: BTreeMap<HarnessId, Limits>,
    entries: BTreeMap<HarnessId, Entry>,
    watchers: BTreeSet<ConnId>,
}

impl Usage {
    /// The machine over each harness's `limits`; a harness not named has no usage.
    #[must_use]
    pub fn new(limits: BTreeMap<HarnessId, Limits>) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }
}

impl Machine for Usage {
    type Call = Call;
    type Note = machine::Unfilled;
    type HarnessCall = machine::Unfilled;
    type HarnessNote = machine::Unfilled;
    type Waiting = Waiting;
    type Due = Due;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        match call {
            Call::List | Call::Refresh => self.list(world, from),
            Call::Watch => {
                self.watch(world, from.conn);
                world.answer(from.conn, from.req, Ok(json!({})));
            }
            Call::Unwatch => {
                self.unwatch(world, from.conn);
                world.answer(from.conn, from.req, Ok(json!({})));
            }
        }
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, _note: Self::Note) {}

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _call: Self::HarnessCall) {
    }

    fn harness_note(&mut self, _world: &mut World, _conn: HarnessConn, _note: Self::HarnessNote) {}

    fn answered(&mut self, _world: &mut World, _waiting: Waiting, _reply: Reply) {}

    fn due(&mut self, world: &mut World, due: Due) {
        match due {
            Due::Reset(slot) => self.due_reset(world, slot),
        }
    }

    fn event(&mut self, _world: &mut World, _event: &machine::Event) {}

    fn closed(&mut self, world: &mut World, conn: ConnId) {
        self.unwatch(world, conn);
    }
}

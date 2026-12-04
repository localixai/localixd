//! The core, layer 1 and sans-IO (AGENTS.md R2, P1): one state machine that owns every session,
//! stream, index entry, ask and harness process, driven by [`Core::on`] alone. It reads no clock,
//! file, socket, process or entropy: the shell gives it an [`Input`] and the moment it happened,
//! and carries out the [`Effect`]s it returns, in order. One owner, no locks, a deterministic
//! order: a test or a simulation feeds a recorded run of inputs and compares the effects (V1, V2).
//!
//! Time is a due moment, never a period (E5): [`Core::next_due`] is the one moment the shell arms
//! a timer for, and [`Input::Due`] is what it sends when that moment comes.
//!
//! Inside, one [`Machine`] per concern, each lent the shared [`World`] for one step and routed
//! here: [`protocol`] (`initialize`), [`sessions`], [`index`], [`access`] (the gate every request
//! passes first), [`files`], [`git`], [`usage`] (each harness's usage, as it says it in its `_meta`
//! by its `limits`), and the harness pool ([`harnesses`], part of the world).
//! `README.md` says which helper owns which module and how one plugs in.

mod clock;
mod core;
mod effect;
mod ids;
mod input;
mod io;
mod machine;
mod peers;
mod world;

pub mod access;
pub mod auth;
pub mod files;
pub mod git;
pub mod harnesses;
pub mod host;
pub mod index;
pub mod protocol;
pub mod route;
pub mod sessions;
pub mod usage;

pub use clock::Deadlines;
pub use core::Core;
pub use effect::{Effect, Level, Log, SessionKey, Spawn, StoreCall};
pub use harnesses::{Checked, HarnessEntry, Launch};
pub use input::{ClientEvent, Ended, HarnessEvent, Input, StoreAnswer};
pub use io::{ASK_LINES, Ask, AskCall, AskFailure, Conversation, Heard};
pub use io::{ChangeFailure, DevicesAnswer, DevicesAsk, HarnessChange};
pub use io::{
    FilesCall, FilesDone, FilesFailure, FilesOp, FolderRead, GitAnswer, GitCall, GitDone,
    GitFailure, GitOp, MachineFacts, Print, ReadAnswer, ReadCall, WatchCall, WatchEvent,
};
pub use localixd_contracts::access::DeviceGrant;
pub use machine::{Caller, Due, Event, HarnessCaller, Machine, Reply, Unfilled, Waiting};
pub use peers::{Peer, Peers, Speaks, Takes};
pub use world::World;

use std::collections::BTreeMap;

use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::HarnessFacts;

/// A client's connection, numbered by the shell; never reused within a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnId(u64);

impl ConnId {
    /// The shell's own number for a connection.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }
}

/// A harness process's connection, numbered by the core when it asks for the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HarnessConn(u64);

impl HarnessConn {
    /// The core's number for a harness process.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// What the core starts from, as the shell read it at boot.
#[derive(Debug, Clone, PartialEq)]
pub struct Boot {
    /// The daemon's version.
    pub version: String,
    /// Every harness, resolved against this machine, in the order clients are told them.
    pub harnesses: Vec<HarnessEntry>,
    /// `harnesses.toml`'s `default`.
    pub default_harness: Option<HarnessId>,
    /// How long a harness process nothing holds keeps running, in milliseconds: `daemon.toml`'s
    /// `[harnesses] idle_minutes`, else [`harnesses::IDLE_MS`].
    pub harness_idle_ms: u64,
    /// The seed of the run's random numbers (the system's entropy, or a simulation's seed).
    pub seed: u64,
    /// The wall clock at the core's moment zero, in milliseconds since the Unix epoch: what
    /// [`World::wall`] counts from (the shell's start, or a simulation's fixed moment).
    pub wall_ms: u64,
    /// What access starts from: the daemon's own folder, how long an ask waits.
    pub access: access::Settings,
    /// What earlier runs learned of each harness (`Store::facts`): the picker offers a harness's
    /// options before it answers this run.
    pub facts: BTreeMap<HarnessId, HarnessFacts>,
    /// The real folder each harness that can run here is asked, before any session, what a
    /// session would offer (`session/options`: its models, modes and commands, learned into its
    /// facts): the person's home. None, nothing is asked before a session (`daemon.toml`'s
    /// `[harnesses] learn = false`, and the tests).
    pub learn_in: Option<String>,
    /// How each harness says its plan's usage in its `_meta` (its definition's `limits`, made
    /// into the core's own [`usage::Limits`] by the composition root); every other harness reads
    /// `not-supported`.
    pub limits: BTreeMap<HarnessId, usage::Limits>,
    /// What each harness's definition says the sessions read by path: its `unguardedModes` and
    /// its `subagents` (made into the core's own [`sessions::Rules`] by the composition root);
    /// a harness not named has neither.
    pub rules: BTreeMap<HarnessId, sessions::Rules>,
}

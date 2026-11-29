//! What the core asks the shell to do (P1). The shell carries each out in the order given and
//! tells the core how it went with a later [`Input`](crate::Input) (an answer with the same
//! [`AskId`], a process's end). Closed like the input; a family adds no variant here, it speaks
//! through [`World`](crate::World)'s calls, which make these.
//!
//! Waiting is not an effect: what is due lives in the core's deadlines and the shell reads the
//! earliest with [`Core::next_due`](crate::Core::next_due) after every input, so there is one
//! timer and one way to arm it (E5).

use std::collections::BTreeMap;

use localixd_contracts::frame::{AskId, ToClient, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::HarnessFacts;
pub use localixd_contracts::store::SessionKey;

use crate::io::{GitCall, ReadCall, WatchCall};
use crate::{ConnId, HarnessConn};

/// One command for the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Send a frame to a client.
    Client(ConnId, ToClient),
    /// Close a client's connection (revoked, too far behind).
    CloseClient(ConnId),
    /// Start a harness process and connect to its stdio as `HarnessConn`; frames for it may
    /// follow at once, and the shell holds them until it runs.
    Spawn(Box<Spawn>),
    /// Send a frame to a harness.
    Harness(HarnessConn, ToHarness),
    /// Stop a harness's process group (SIGTERM, SIGKILL after the grace); its end comes back as
    /// [`HarnessEvent::Ended`](crate::HarnessEvent::Ended).
    Stop(HarnessConn),
    /// A call to the store; its answer comes back as [`Input::Store`](crate::Input::Store).
    Store(AskId, StoreCall),
    /// A bounded read.
    Read(AskId, ReadCall),
    /// A git run.
    Git(AskId, GitCall),
    /// A watch opened or closed (the session index).
    Watch(WatchCall),
    /// A line for the log (S7: what happened and to what, never what a call carried).
    Log(Log),
    /// Nothing runs any more after [`Input::Shutdown`](crate::Input::Shutdown): the shell ends.
    Exit,
    /// A call to the keeper of `access.toml` and `devices.json` (`_ai.localix/devices/*`); its
    /// answer comes back as [`Input::Devices`](crate::Input::Devices).
    Devices(AskId, crate::io::DevicesAsk),
}

/// A harness process to start: its literal argv and its whole environment (S3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawn {
    /// The connection its stdio becomes.
    pub conn: HarnessConn,
    /// Which harness it is, for the log.
    pub harness: HarnessId,
    /// Its argv, the program first.
    pub argv: Vec<String>,
    /// Its whole environment.
    pub env: BTreeMap<String, String>,
}

/// A call to the store port (`localixd_contracts::store::Store`), one per method.
#[derive(Debug, Clone, PartialEq)]
pub enum StoreCall {
    /// The daemon's id for a harness session, made on first sight.
    IdFor {
        /// The harness.
        harness: HarnessId,
        /// Its session id.
        harness_session: String,
        /// The folder it runs in.
        cwd: String,
    },
    /// The record of one of the daemon's ids.
    Get(SessionId),
    /// The daemon's id for a harness session it has seen, without making one.
    Find {
        /// The harness.
        harness: HarnessId,
        /// Its session id.
        harness_session: String,
    },
    /// Points an id at another harness session.
    Rebind {
        /// The daemon's id.
        id: SessionId,
        /// The harness.
        harness: HarnessId,
        /// Its new session id.
        harness_session: String,
    },
    /// Forgets an id.
    Remove(SessionId),
    /// Keeps a title the person gave.
    Rename {
        /// The daemon's id.
        id: SessionId,
        /// The title.
        title: String,
    },
    /// What is known of a harness.
    Facts(HarnessId),
    /// Merges what was learned of a harness.
    SaveFacts {
        /// The harness.
        harness: HarnessId,
        /// What changed.
        change: Box<HarnessFacts>,
    },
    /// The record of each harness session, the daemon's id made on first sight (the port's
    /// `records`: one transaction for them all): the session index's read of a harness's list
    /// page.
    Records(Vec<SessionKey>),
    /// Marks an id as kept by its harness: its first turn (D5).
    Keep(SessionId),
}

/// How much a log line matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Something went wrong that the daemon got past.
    Warn,
    /// Something a person may want to know happened.
    Info,
    /// Detail for a developer.
    Debug,
}

/// A log line: an event name and its fields (obs-structured-fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Log {
    /// How much it matters.
    pub level: Level,
    /// What happened, as a dotted name (`harness.ended`).
    pub event: &'static str,
    /// What it happened to.
    pub fields: Vec<(&'static str, String)>,
}

impl Log {
    /// A line with no fields yet.
    #[must_use]
    pub const fn new(level: Level, event: &'static str) -> Self {
        Self {
            level,
            event,
            fields: Vec::new(),
        }
    }

    /// The same line with one more field.
    #[must_use]
    pub fn with(mut self, key: &'static str, value: impl std::fmt::Display) -> Self {
        self.fields.push((key, value.to_string()));
        self
    }
}

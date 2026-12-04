//! The store port: what the daemon keeps on the machine and nowhere else (D5): which harness
//! session each of its session ids stands for and whether the harness keeps it yet, the titles
//! people gave, and each harness's last facts (its options, slash commands, sign-in methods and
//! plan windows).
//! The adapter is `localixd-store` (SQLite in a recorded format, `STORE_VERSION`, so a machine
//! keeps its ids from one build to the next).

use serde::{Deserialize, Serialize};

use crate::acp::{AuthMethod, AvailableCommand, SessionConfigOption};
use crate::ext::usage::UsageWindow;
use crate::ids::{HarnessId, SessionId};

/// One of the daemon's sessions: the id clients see, and the harness session it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    /// The daemon's id.
    pub id: SessionId,
    /// The harness it runs in.
    pub harness: HarnessId,
    /// The harness's own id for it.
    pub harness_session: String,
    /// Its folder, absolute and real (S2).
    pub cwd: String,
    /// The title the person gave it, over any the harness gives.
    pub title: Option<String>,
    /// Whether its harness keeps it: it had a turn, or the harness listed it. The agents keep a
    /// session only once it has a message, so one not kept holds nothing there, and a harness
    /// that no longer finds it has lost nothing: it is made anew there (D5).
    pub kept: bool,
}

/// A harness session as the store keys it, with the folder it was first seen in: what
/// [`Store::records`] is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKey {
    /// The harness.
    pub harness: HarnessId,
    /// Its session id.
    pub harness_session: String,
    /// The folder it runs in.
    pub cwd: String,
}

/// What the store can fail with. A damaged entry is not an error: it reads as nothing known (S4).
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The file has another format; there are no migrations before launch.
    #[error("the store has version {found}; this daemon reads version {expected} only")]
    Version {
        /// The version in the file.
        found: u32,
        /// The version this daemon writes.
        expected: u32,
    },
    /// A rebind onto a harness session another of the daemon's ids already stands for.
    #[error("the harness session is another session's")]
    Taken,
    /// The database refused a read or a write; the cause is the adapter's own error.
    #[error("the store failed")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// What the daemon last learned about a harness, kept between runs so a
/// client sees a harness's options before it starts again. Every key optional and left out
/// when unknown, so a change names only what it sets; the store merges a change into what it
/// has, key by key.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessFacts {
    /// The harness's session options (models, modes), as it last reported them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<SessionConfigOption>>,
    /// The version of the harness's command when `options` were learned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options_at: Option<String>,
    /// How the harness signs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_methods: Option<Vec<AuthMethod>>,
    /// The harness's slash commands, as it last offered them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<HarnessCommands>,
    /// The launch at which the harness was found to offer no `session/options`: it is not
    /// started again to learn its options before a session until its version or command changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_options: Option<Launched>,
    /// Its plan windows as it last said them, so a client sees them after a restart, with their
    /// age, before the harness says them again (S8: only what its `limits` read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<KeptUsage>,
}

/// A harness's plan windows as it last said them, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptUsage {
    /// Each window, in the order it was first said.
    pub windows: Vec<UsageWindow>,
    /// When it last said them, in milliseconds since the Unix epoch.
    pub said_at_ms: u64,
}

/// A harness as it was launched: its version found, and its command.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launched {
    /// The version found of its command, when one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Its command, as it is run.
    pub argv: Vec<String>,
}

/// A harness's slash commands as it last offered them: per folder, since a project adds commands
/// of its own, and the latest in any folder for one not seen yet. The core bounds how many
/// folders it keeps and writes the whole of it each time, so the store's key-by-key merge
/// replaces it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessCommands {
    /// The latest the harness offered, in any folder.
    pub latest: Vec<AvailableCommand>,
    /// Each folder's latest, the most recently seen last.
    pub folders: Vec<FolderCommands>,
}

/// The slash commands a harness last offered in one folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderCommands {
    /// The folder, its real path (S2).
    pub cwd: String,
    /// What the harness offered there.
    pub commands: Vec<AvailableCommand>,
}

/// The store, as the shell calls it: synchronous, run off the async threads by the shell
/// (async-spawn-blocking), each call one short transaction.
pub trait Store: Send {
    /// The daemon's id for a harness session, made on first sight and stable after; one made
    /// here is not kept by its harness yet ([`Store::keep`] says when it is).
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the write.
    fn id_for(
        &mut self,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) -> Result<SessionId, StoreError>;

    /// The record of each harness session in `keys`, in their order, the daemon's id made on
    /// first sight for each (as [`Store::id_for`] makes it, but kept: the harness listed it; a
    /// key repeated gets one id). All the
    /// ids one call makes are kept in one transaction, durable before the call returns: the
    /// session index's read of a harness's list page, one commit for the page.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the read or the write; then no id of
    /// the call is kept.
    fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, StoreError>;

    /// The record of one of the daemon's ids.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the read.
    fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, StoreError>;

    /// The daemon's id for a harness session it has seen, without making one.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the read.
    fn find(
        &self,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<Option<SessionId>, StoreError>;

    /// Points one of the daemon's ids at another harness session, not kept by its harness yet
    /// (a session with no turn moved to another harness, or made anew in its own). An unknown id
    /// is left alone.
    ///
    /// # Errors
    /// [`StoreError::Taken`] when another id stands for that harness session;
    /// [`StoreError::Backend`] when the database refuses the write.
    fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<(), StoreError>;

    /// Marks one of the daemon's ids as kept by its harness (its first turn). An unknown id is
    /// left alone.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the write.
    fn keep(&mut self, id: &SessionId) -> Result<(), StoreError>;

    /// Forgets one of the daemon's ids; its harness session, seen again, gets a new one.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the write.
    fn remove(&mut self, id: &SessionId) -> Result<(), StoreError>;

    /// Keeps the title a person gave a session. An unknown id is left alone.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the write.
    fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), StoreError>;

    /// What the daemon last learned about a harness; nothing known is the empty value.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the read.
    fn facts(&self, harness: &HarnessId) -> Result<HarnessFacts, StoreError>;

    /// Merges `change` into what is known about a harness, key by key.
    ///
    /// # Errors
    /// [`StoreError::Backend`] when the database refuses the write.
    fn save_facts(&mut self, harness: &HarnessId, change: &HarnessFacts) -> Result<(), StoreError>;
}

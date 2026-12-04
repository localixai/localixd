//! Bounded reads the core asks for and their answers: a session's folder, a session file's print,
//! the files family's calls and a harness's program asked for its usage; `localixd-fs` reads and `localixd-files` decides.

use localixd_contracts::ext::manage::RegistryAgent;

use super::ask::{Ask, AskFailure};
use super::files_call::{FilesCall, FilesDone, FilesFailure};
use super::harness_change::{ChangeFailure, HarnessChange};
use super::machine_facts::MachineFacts;

/// A read the core asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadCall {
    /// Whether an absolute path is a folder on this machine, and its real path (links
    /// resolved): every harness is handed a session's folder by its real path, as each stores and
    /// filters by folder its own way.
    Folder(String),
    /// Which file is at a path now and how it ends ([`Print`]): a harness's session file,
    /// compared with the print the sessions kept to tell whether it changed.
    Print(String),
    /// A call on a folder's files (`_ai.localix/files/*`): a read, or a change the shell makes
    /// atomically (`FilesOp`).
    Files(Box<FilesCall>),
    /// What this machine is (`_ai.localix/machine/info`).
    Machine,
    /// Every harness checked against this machine again (`_ai.localix/harnesses/refresh`): the
    /// registry fetched and the agents installed here found again, then each command and
    /// version, as at boot. `network`: the registry fetched again (a client's refresh), else
    /// the machine alone (a change heard in an install folder).
    Harnesses {
        /// Whether the registry is fetched again.
        network: bool,
    },
    /// A client's change of the harnesses (`_ai.localix/harnesses/add`, `harnesses/remove`),
    /// made before the check that follows it; its step is reported as the warm-up's are.
    HarnessChange(HarnessChange),
    /// Every agent the ACP registry lists, fetched now, as this machine would take each
    /// (`_ai.localix/harnesses/available`).
    RegistryAgents,
    /// A harness's own program asked for its usage over stdio (its `limits`' `ask`, S8), within
    /// a deadline the shell keeps (S6).
    Ask(Box<Ask>),
}

/// A read's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadAnswer {
    /// What the path of a [`ReadCall::Folder`] is.
    Folder(FolderRead),
    /// What the file of a [`ReadCall::Print`] is now; `None` when no regular file is there, or
    /// the machine would not say (either is a file not known unchanged).
    Print(Option<Print>),
    /// What a [`ReadCall::Files`] did, or why not.
    Files(Result<FilesDone, FilesFailure>),
    /// What a [`ReadCall::Machine`] found.
    Machine(Box<MachineFacts>),
    /// What a [`ReadCall::Harnesses`] found, every harness as at boot; or why the check could
    /// not be made (a `harnesses.toml` that no longer reads).
    Harnesses(Result<Vec<crate::harnesses::HarnessEntry>, String>),
    /// What a [`ReadCall::HarnessChange`] did: what the person should know of it, a line each;
    /// or why it was not made.
    HarnessChanged(Result<Vec<String>, ChangeFailure>),
    /// What a [`ReadCall::RegistryAgents`] found, or why the registry could not be read.
    RegistryAgents(Result<Vec<RegistryAgent>, String>),
    /// What a [`ReadCall::Ask`]'s program answered last: its `result`; or why there was none.
    Asked(Result<serde_json::Value, AskFailure>),
}

/// Which file a path is and how it ends: two prints differ when the file was replaced (another
/// `dev` or `ino`), grew or shrank, or had its last bytes rewritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Print {
    /// The device it is on.
    pub dev: u64,
    /// Its inode on that device.
    pub ino: u64,
    /// Its size in bytes.
    pub size: u64,
    /// The SHA-256 of its last `min(size, 4096)` bytes.
    pub tail: [u8; 32],
}

/// What a path asked as a folder turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderRead {
    /// A folder, by its real path.
    Real(String),
    /// Nothing is there.
    Missing,
    /// Something other than a folder is there.
    NotAFolder,
}

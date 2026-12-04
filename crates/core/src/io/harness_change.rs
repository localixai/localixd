//! A change of the harnesses a client asks for (`_ai.localix/harnesses/add`, `harnesses/remove`):
//! one of the registry's agents added, one defined by its command, or one of either taken away.
//! The core names it by id alone and carries a command as the client gave it; the shell installs,
//! writes or removes it, as `localixd harness add` does (D1).

use localixd_contracts::ext::manage::HarnessCommand;
use localixd_contracts::ids::HarnessId;

/// What a client asked to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessChange {
    /// The registry's agent `id` added; installed again when it is added already and `force`.
    Add {
        /// The agent's id in the registry.
        id: HarnessId,
        /// Whether it is installed again when added already.
        force: bool,
    },
    /// A harness of the client's own, `id` run by `command`, written into `harnesses.toml` as a
    /// whole entry; it replaces the whole entry of `id` there when `force`.
    Define {
        /// The new harness's id.
        id: HarnessId,
        /// How to run it.
        command: HarnessCommand,
        /// Whether the whole entry of `id` in `harnesses.toml` is replaced.
        force: bool,
    },
    /// The harness `id` taken away: a whole entry of `harnesses.toml` out of the file, or an
    /// agent added from the registry with its builds.
    Remove {
        /// The harness's id.
        id: HarnessId,
    },
}

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeFailure {
    /// It may not be made as asked: an id the registry does not list, one taken already, one
    /// never added or not a whole entry, an agent this machine cannot run. The client asked
    /// wrong (`-32602`).
    Refused(String),
    /// It was tried and failed: the registry or a build could not be fetched or checked.
    Failed(String),
}

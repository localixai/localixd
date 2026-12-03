//! A change of the harnesses a client asks for (`_ai.localix/harnesses/add`, `harnesses/remove`):
//! one of the registry's agents added, or one added from it taken away. The core names it by id
//! alone; the shell installs or removes it, as `localixd harness add` does (D1).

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
    /// The agent `id`, added from the registry, taken away with its builds.
    Remove {
        /// The harness's id.
        id: HarnessId,
    },
}

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeFailure {
    /// It may not be made as asked: an id the registry does not list, one added already, one
    /// never added, an agent this machine cannot run. The client asked wrong (`-32602`).
    Refused(String),
    /// It was tried and failed: the registry or a build could not be fetched or checked.
    Failed(String),
}

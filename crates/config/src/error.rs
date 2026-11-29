//! Why a configuration file is refused or its harnesses cannot be merged (err-thiserror-lib). The
//! words are fixed where a person reads them (`localixd harnesses`, the log), and every error keeps
//! its cause (err-source-chain). Which file it was is the caller's to add: it is the one that read
//! it.

use localixd_contracts::ids::HarnessId;

use crate::icon::IconProblem;

/// Why a file's text does not say what its file takes.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// Not TOML, or a key or value the file does not take (with where it is in the text).
    #[error(transparent)]
    Toml(#[from] toml::de::Error),
    /// A value that cannot be written as TOML: a bug of the type written, never of the person's.
    #[error(transparent)]
    Write(#[from] toml::ser::Error),
    /// Not JSON, or a key or value the file does not take.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A `[[harness]]` entry that is no whole definition, change or hiding.
    #[error("harness[{index}]: {cause}")]
    Entry {
        /// The entry's place in the file, from 0.
        index: usize,
        /// What was wrong with it.
        #[source]
        cause: toml::de::Error,
    },
    /// One id with two entries: a mistake, not an override.
    #[error("harness {0} is listed twice in harnesses.toml")]
    Twice(HarnessId),
    /// One id twice in `harnesses.installed.json`.
    #[error("{0} twice")]
    InstalledTwice(HarnessId),
}

/// Why the harnesses of every source cannot be merged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MergeError {
    /// An icon the person or an installed harness gives is not a plain drawing (S5).
    #[error("harness {id}: its icon {problem}")]
    Icon {
        /// The harness.
        id: HarnessId,
        /// What is wrong with its icon.
        #[source]
        problem: IconProblem,
    },
    /// An entry `extends` an id no source gives (a typo in its base).
    #[error("harness {id} extends unknown {base}")]
    ExtendsUnknown {
        /// The entry.
        id: HarnessId,
        /// The id it extends.
        base: HarnessId,
    },
}

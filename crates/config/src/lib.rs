//! The person's configuration, layer 1 and sans-IO (AGENTS.md R2, P1): `harnesses.toml`,
//! `access.toml`, `daemon.toml`, `devices.json`, `harnesses.installed.json` and `link.invite`
//! parsed from their text (unknown keys are errors), the harnesses of every source merged with
//! their precedence and checked against facts of the machine, and the TOML files edited with the
//! person's comments and layout kept; icons checked to be inert (S5). Reading and writing the
//! files, finding commands and running version calls are the adapters' (`localixd-fs`,
//! `localixd-process`): this crate takes and returns text and values.

pub mod access;
pub mod daemon;
pub mod environment;
pub mod error;
pub mod harnesses;
pub mod icon;
pub mod json;
pub mod merge;
pub mod path;
pub mod probe;
pub mod resolve;

mod edit;

pub use edit::Edited;
pub use error::{ConfigError, MergeError};

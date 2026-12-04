//! Harnesses added and removed by a client: the registry's agents and how each would be installed
//! here (`_ai.localix/harnesses/available`), one added from it or by its command
//! (`harnesses/add`) and one taken away (`harnesses/remove`). A harness is named by its id alone:
//! what an agent is and how it is run is the registry's data or the person's, never the daemon's
//! (D1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ext::harnesses::HarnessDetail;
use crate::ids::HarnessId;
use crate::wire::{Meta, NonEmpty, WireError, chars_within, present, text};

text!(
    /// A harness's name as a person reads it: 1 to 80 characters.
    CommandName,
    "a name of 1 to 80 characters",
    |text| chars_within(text, 1, 80).then_some(text)
);

text!(
    /// The name of a variable a harness is given (`[A-Z_][A-Z0-9_]*`), as `harnesses.toml`'s `env`
    /// takes it.
    VariableName,
    "an environment variable name",
    |text| {
        let (first, rest) = text.as_bytes().split_first()?;
        let head = first.is_ascii_uppercase() || *first == b'_';
        let tail = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_';
        (head && rest.iter().all(tail)).then_some(text)
    }
);

/// A harness's literal argv, never a shell: at least one argument, each non-empty, the command
/// an absolute path or a bare name looked up on `PATH`, never a relative path (it would run
/// whatever sits at it under the daemon's folder), as `harnesses.toml`'s `argv` takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<NonEmpty>", into = "Vec<NonEmpty>")]
pub struct CommandArgv(Vec<NonEmpty>);

impl CommandArgv {
    /// The arguments, the command first.
    #[must_use]
    pub fn args(&self) -> &[NonEmpty] {
        &self.0
    }
}

impl TryFrom<Vec<NonEmpty>> for CommandArgv {
    type Error = WireError;

    fn try_from(args: Vec<NonEmpty>) -> Result<Self, Self::Error> {
        let Some(command) = args.first() else {
            return Err(WireError::new("an argv of at least one argument", &"[]"));
        };
        let command = command.as_str();
        if command.starts_with('/') || !command.contains('/') {
            Ok(Self(args))
        } else {
            Err(WireError::new(
                "a command that is an absolute path or a bare name, not a relative path",
                &command,
            ))
        }
    }
}

impl From<CommandArgv> for Vec<NonEmpty> {
    fn from(argv: CommandArgv) -> Self {
        argv.0
    }
}

/// A harness a client defines by its command (`harnesses/add` with `command`): an ACP agent the
/// registry need not list, written into the person's `harnesses.toml` as a whole entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessCommand {
    /// What to call it.
    pub name: CommandName,
    /// How to run it.
    pub argv: CommandArgv,
    /// Variables set for it, beside the base set every harness gets.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub env: Option<BTreeMap<VariableName, String>>,
}

/// One agent the ACP registry lists, as this machine would take it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct RegistryAgent {
    /// Its id, the harness's once added.
    pub id: HarnessId,
    /// Its name.
    pub name: String,
    /// The version the registry lists.
    pub version: String,
    /// What it is, in the registry's words.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// Its icon, when the daemon keeps one: a standalone SVG, drawn as an image.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<String>,
    /// How it would be installed here, in words; absent when it cannot be.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub install: Option<String>,
    /// Why it cannot be installed here; absent when it can.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub unavailable: Option<String>,
    /// Whether it was added from the registry (`harnesses/add`, `localixd harness add`).
    pub added: bool,
}

/// `_ai.localix/harnesses/available`'s result: every agent the registry lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesAvailableResult {
    /// The agents, in the registry's order.
    pub agents: Vec<RegistryAgent>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/add`'s params: the registry's agent to add, or, with `command`, a
/// harness of the client's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesAddParams {
    /// The agent's id in the registry; with `command`, the new harness's id.
    pub id: HarnessId,
    /// Installs it again when it is added already; with `command`, replaces the whole entry of
    /// `harnesses.toml` with this id.
    #[serde(default)]
    pub force: bool,
    /// The harness's command: it is written into `harnesses.toml`, and the registry is not read.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command: Option<HarnessCommand>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/add`'s result: every harness checked again once it is added, the ids
/// that changed, and what the person should know of it (what was passed over, what it is given).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesAddResult {
    /// Every harness, checked again.
    pub harnesses: Vec<HarnessDetail>,
    /// The ids whose state changed, the one added among them.
    pub changed: Vec<HarnessId>,
    /// What the person should know of it, a line each.
    pub notes: Vec<String>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/remove`'s params: the harness to take away, one added from the registry
/// or a whole entry of `harnesses.toml` (`HarnessDetail::removable`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesRemoveParams {
    /// The harness's id.
    pub id: HarnessId,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/remove`'s result: every harness checked again once it is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesRemoveResult {
    /// Every harness, checked again.
    pub harnesses: Vec<HarnessDetail>,
    /// The ids whose state changed, the one removed among them.
    pub changed: Vec<HarnessId>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(
    HarnessCommand,
    RegistryAgent,
    HarnessesAvailableResult,
    HarnessesAddParams,
    HarnessesAddResult,
    HarnessesRemoveParams,
    HarnessesRemoveResult,
);

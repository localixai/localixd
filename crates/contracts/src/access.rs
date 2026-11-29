//! What a connection may do: the same vocabulary for every client on every transport. A device is
//! granted a decision per capability; the scoped ones count only inside its folders and harnesses.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{DeviceId, HarnessId};
use crate::wire::present;

mod ask;
mod scope;

pub use ask::{
    ASK_TIMEOUT_SECONDS, AccessAnswer, AccessAskParams, AccessAskResult, AccessChanged, AskTarget,
    AskedFor,
};
pub use scope::{normal, within};

/// Everything a device may be granted, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Capability {
    /// See sessions: the list, their history, a turn as it streams. Scoped.
    #[serde(rename = "sessions.read")]
    SessionsRead,
    /// Write to an agent: prompts and their attachments. Scoped.
    #[serde(rename = "sessions.prompt")]
    SessionsPrompt,
    /// Answer an agent's permission requests and forms. Scoped.
    #[serde(rename = "sessions.approve")]
    SessionsApprove,
    /// Cancel a turn.
    #[serde(rename = "sessions.cancel")]
    SessionsCancel,
    /// Start or resume a session. Scoped.
    #[serde(rename = "sessions.start")]
    SessionsStart,
    /// Change a session's options: its model and its mode. Scoped.
    #[serde(rename = "sessions.configure")]
    SessionsConfigure,
    /// Close and delete sessions.
    #[serde(rename = "sessions.delete")]
    SessionsDelete,
    /// Look at folders on this machine (a folder picker). Scoped.
    #[serde(rename = "fs.browse")]
    FsBrowse,
    /// List and read files in a folder, and follow its changes. Scoped.
    #[serde(rename = "files.read")]
    FilesRead,
    /// Write files in a folder: make, rename, move and delete them. Scoped.
    #[serde(rename = "files.write")]
    FilesWrite,
    /// Change a folder's git repository. Scoped.
    #[serde(rename = "git.write")]
    GitWrite,
    /// See how much of each harness's subscription is used. Bounded by the device's harnesses.
    #[serde(rename = "usage.read")]
    UsageRead,
    /// Sign a harness in or out of its account.
    #[serde(rename = "agents.login")]
    AgentsLogin,
    /// Name MCP servers that run as programs on this machine, or reach its private network.
    #[serde(rename = "mcp.local")]
    McpLocal,
    /// Update the daemon and the harnesses.
    #[serde(rename = "daemon.update")]
    DaemonUpdate,
    /// Pair, revoke and change devices, answer their asks, read the access log.
    #[serde(rename = "devices.manage")]
    DevicesManage,
}

impl Capability {
    /// Every capability, in the contract's order.
    pub const ALL: [Self; 16] = [
        Self::SessionsRead,
        Self::SessionsPrompt,
        Self::SessionsApprove,
        Self::SessionsCancel,
        Self::SessionsStart,
        Self::SessionsConfigure,
        Self::SessionsDelete,
        Self::FsBrowse,
        Self::FilesRead,
        Self::FilesWrite,
        Self::GitWrite,
        Self::UsageRead,
        Self::AgentsLogin,
        Self::McpLocal,
        Self::DaemonUpdate,
        Self::DevicesManage,
    ];

    /// Whether it counts only inside the device's folders and harnesses (`SCOPED`).
    #[must_use]
    pub const fn scoped(self) -> bool {
        match self {
            Self::SessionsRead
            | Self::SessionsPrompt
            | Self::SessionsApprove
            | Self::SessionsStart
            | Self::SessionsConfigure
            | Self::FsBrowse
            | Self::FilesRead
            | Self::FilesWrite
            | Self::GitWrite => true,
            Self::SessionsCancel
            | Self::SessionsDelete
            | Self::UsageRead
            | Self::AgentsLogin
            | Self::McpLocal
            | Self::DaemonUpdate
            | Self::DevicesManage => false,
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// What a device was granted for one capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// It may.
    Allow,
    /// A device that manages devices is asked each time (`_ai.localix/access/ask`).
    Ask,
    /// It may not.
    Deny,
}

/// One decision for every capability: on the wire an object naming each of them, so a grant
/// that leaves one out does not parse (the contract's `required`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Decisions([Decision; 16]);

impl Decisions {
    /// The same decision for every capability.
    #[must_use]
    pub const fn all(decision: Decision) -> Self {
        Self([decision; 16])
    }

    /// The decision for `capability`.
    #[must_use]
    pub const fn of(&self, capability: Capability) -> Decision {
        self.0[capability.index()]
    }

    /// These decisions with `capability` decided `decision`.
    #[must_use]
    pub const fn with(mut self, capability: Capability, decision: Decision) -> Self {
        self.0[capability.index()] = decision;
        self
    }
}

impl Serialize for Decisions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(Capability::ALL.iter().map(|each| (each, self.of(*each))))
    }
}

impl<'de> Deserialize<'de> for Decisions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let named = BTreeMap::<Capability, Decision>::deserialize(deserializer)?;
        let mut decisions = [Decision::Deny; 16];
        for capability in Capability::ALL {
            let Some(decision) = named.get(&capability) else {
                return Err(serde::de::Error::custom(format_args!(
                    "a grant decides every capability; {capability:?} is missing"
                )));
            };
            decisions[capability.index()] = *decision;
        }
        Ok(Self(decisions))
    }
}

/// What a connection's device was granted, as `initialize` says it in `ai.localix/daemon`: a
/// client hides what it may not do. Absent `folders` or `harnesses` means every one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DeviceGrant {
    /// The device.
    pub device: DeviceId,
    /// What the person calls it.
    pub name: String,
    /// One per capability.
    pub decisions: Decisions,
    /// The folders the scoped capabilities count in.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub folders: Option<Vec<String>>,
    /// The harnesses the scoped capabilities count in.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub harnesses: Option<Vec<HarnessId>>,
}

impl DeviceGrant {
    /// The grant of the person at this machine when `access.toml` says nothing of them:
    /// everything.
    #[must_use]
    pub fn owner() -> Self {
        Self {
            device: DeviceId::local(),
            name: "This machine".to_owned(),
            decisions: Decisions::all(Decision::Allow),
            folders: None,
            harnesses: None,
        }
    }
}

/// The code a call is refused with for want of a capability; its `data` is an [`AccessRefusal`].
pub const ACCESS_REFUSED: i32 = -32003;

/// Why a call was refused for want of access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusalReason {
    /// The device's grant does not allow it.
    NotGranted,
    /// The device was asked about and a manager said no.
    Denied,
    /// Nobody answered the ask in time.
    Timeout,
    /// The grant says ask, and no device that manages devices is connected.
    NobodyToAsk,
    /// The device was revoked while the call waited.
    Revoked,
}

/// The `data` of an [`ACCESS_REFUSED`] error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AccessRefusal {
    /// The capability the call needed.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub capability: Option<Capability>,
    /// Why it was refused.
    pub reason: RefusalReason,
}

crate::wire::objects!(DeviceGrant, AccessRefusal,);

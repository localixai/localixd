//! Asking a manager (`_ai.localix/access/ask`) and telling a device its new grant
//! (`_ai.localix/access/changed`).

use serde::{Deserialize, Serialize};

use super::{Capability, DeviceGrant};
use crate::ids::{DeviceId, HarnessId};
use crate::wire::{Meta, present};

/// How long an asked call waits for a manager's answer unless `access.toml` says otherwise.
pub const ASK_TIMEOUT_SECONDS: u16 = 60;

/// A manager's answer to an ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessAnswer {
    /// This call only.
    Once,
    /// This session.
    Session,
    /// From now on: the grant is changed.
    Always,
    /// No.
    Deny,
}

/// The device an ask is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AskedFor {
    /// Its id.
    pub id: DeviceId,
    /// What the person calls it.
    pub name: String,
}

/// What the call asked about touches.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AskTarget {
    /// The folder.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub folder: Option<String>,
    /// The harness.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub harness: Option<HarnessId>,
}

/// `_ai.localix/access/ask`'s params: whether another device may do what its grant says to ask
/// about. The first answer wins; never put to the device that asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AccessAskParams {
    /// The device that asks.
    pub device: AskedFor,
    /// What it needs.
    pub capability: Capability,
    /// What the call touches.
    pub target: AskTarget,
    /// The method it called.
    pub method: String,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/access/ask`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AccessAskResult {
    /// The manager's answer.
    pub answer: AccessAnswer,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/access/changed`: this connection's device was granted something else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AccessChanged {
    /// The whole new grant, as `initialize` gave it.
    pub access: DeviceGrant,
}

crate::wire::objects!(
    AskedFor,
    AskTarget,
    AccessAskParams,
    AccessAskResult,
    AccessChanged,
);

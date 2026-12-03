//! Harnesses added and removed by a client: the registry's agents and how each would be installed
//! here (`_ai.localix/harnesses/available`), one added from it (`harnesses/add`) and one taken
//! away (`harnesses/remove`). A harness is named by its id alone: what an agent is and how it is
//! installed is the registry's data, never the daemon's (D1).

use serde::{Deserialize, Serialize};

use crate::ext::harnesses::HarnessDetail;
use crate::ids::HarnessId;
use crate::wire::{Meta, present};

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

/// `_ai.localix/harnesses/add`'s params: the registry's agent to add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesAddParams {
    /// The agent's id in the registry.
    pub id: HarnessId,
    /// Installs it again when it is added already.
    #[serde(default)]
    pub force: bool,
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

/// `_ai.localix/harnesses/remove`'s params: the added agent to take away.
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
    RegistryAgent,
    HarnessesAvailableResult,
    HarnessesAddParams,
    HarnessesAddResult,
    HarnessesRemoveParams,
    HarnessesRemoveResult,
);

//! The machine the daemon runs on.

use serde::{Deserialize, Serialize};

use crate::time::Timestamp;
use crate::wire::{Count, Meta, chars_within, present, text};

fn machine_name(text: &str) -> Option<&str> {
    chars_within(text, 1, 60).then_some(text)
}

text!(
    /// What the person calls the machine: 1 to 60 characters.
    MachineName,
    "a machine name",
    machine_name
);

/// The daemon itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    /// Its version.
    pub version: String,
    /// When it started.
    pub started_at: Timestamp,
    /// How long it has run.
    pub uptime_seconds: Count,
}

/// `_ai.localix/machine/info`'s result: the system, processor, name and memory, and the
/// daemon's version and uptime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct MachineInfoResult {
    /// The system (`darwin`, `linux`).
    pub os: String,
    /// The system's own name for its release.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub os_name: Option<String>,
    /// The kernel's release.
    pub kernel: String,
    /// The processor's architecture.
    pub arch: String,
    /// What the person calls the machine.
    pub name: MachineName,
    /// Its host name.
    pub hostname: String,
    /// Its processors.
    pub cpus: Count,
    /// Its memory, in bytes.
    pub memory: Count,
    /// The daemon.
    pub daemon: DaemonInfo,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(DaemonInfo, MachineInfoResult,);

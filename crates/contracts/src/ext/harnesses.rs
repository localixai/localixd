//! Harnesses as clients see them: a name and an icon to
//! show, nothing to branch on (D1).

use serde::{Deserialize, Serialize};

use crate::ids::HarnessId;
use crate::wire::{Meta, present};

/// Whether a harness can run here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessStateKind {
    /// It runs.
    Ready,
    /// It runs, older than it was tested with.
    Outdated,
    /// It does not: its command is not found.
    Missing,
    /// It does not: it answered a start with an ACP version that is neither v1 nor v2 (D3).
    Unsupported,
}

/// Where a harness comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessSource {
    /// Installed from the ACP registry.
    Installed,
    /// The person's `harnesses.toml`.
    Config,
    /// Found already installed on this machine.
    Detected,
}

/// A harness as every client may see it. The icon is a standalone SVG to draw as an image (S5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessSummary {
    /// Its id.
    pub id: HarnessId,
    /// Its name.
    pub name: String,
    /// A line about it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// Its icon.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<String>,
    /// Whether it can run here.
    pub state: HarnessStateKind,
    /// Where it comes from.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub source: Option<HarnessSource>,
}

/// A harness with what a person needs to make it run: the command it looks for, the version
/// found and the one it was tested with, and lines to install or upgrade it that a client shows
/// for the person to copy. The daemon never runs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessDetail {
    /// What every client sees.
    #[serde(flatten)]
    pub summary: HarnessSummary,
    /// The command it looks for.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub command: Option<String>,
    /// The version found.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub found: Option<String>,
    /// The version it was tested with.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tested: Option<String>,
    /// A line to install it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub install: Option<String>,
    /// A line to upgrade it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub upgrade: Option<String>,
    /// A page that says more.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub url: Option<String>,
}

/// `_ai.localix/harnesses/list`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesListResult {
    /// Every harness the daemon knows, as it last checked them.
    pub harnesses: Vec<HarnessDetail>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/refresh`'s result: the new list, with the ids whose state changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesRefreshResult {
    /// Every harness, checked again.
    pub harnesses: Vec<HarnessDetail>,
    /// The ids whose state changed.
    pub changed: Vec<HarnessId>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/harnesses/changed`: every harness the device may use, and the ids that changed,
/// a removed one among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessesChanged {
    /// Every harness, as `_ai.localix/harnesses/list` gives them.
    pub harnesses: Vec<HarnessDetail>,
    /// The ids that changed.
    pub changed: Vec<HarnessId>,
}

crate::wire::objects!(
    HarnessSummary,
    HarnessDetail,
    HarnessesListResult,
    HarnessesRefreshResult,
    HarnessesChanged,
);

//! How much of each harness's plan is used: a percent and a reset time per window, never money or
//! tokens, as the harness itself says it while it works (its definition's `limits`).

use serde::{Deserialize, Serialize};

use crate::ids::HarnessId;
use crate::time::Timestamp;
use crate::wire::{Count, Meta, Percent, present, text};

/// Whether a harness says anything of its usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageState {
    /// It does: its windows are what it last said (none before it says one).
    Ok,
    /// Not to be had (`reason` says why).
    Unavailable,
}

/// Why a harness's usage is not `ok`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UsageReason {
    /// The harness's definition says nothing of how it tells its usage (no `limits`).
    NotSupported,
}

/// `[a-z]` and then `[a-z0-9_]`: a window's id.
fn window_id(text: &str) -> Option<&str> {
    let (first, rest) = text.as_bytes().split_first()?;
    let tail = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_';
    (first.is_ascii_lowercase() && rest.iter().all(tail)).then_some(text)
}

text!(
    /// A usage window's id (`five_hour`, `weekly`).
    WindowId,
    "a usage window id",
    window_id
);

/// One window of a plan: how much of it is used and when it resets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    /// Its id.
    pub id: WindowId,
    /// What to call it.
    pub label: String,
    /// How much is used.
    pub used_percent: Percent,
    /// When it resets.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub resets_at: Option<Timestamp>,
    /// When the figure was seen.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub seen_at: Option<Timestamp>,
}

/// One harness's usage as it last said it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct HarnessUsage {
    /// The harness.
    pub harness: HarnessId,
    /// Whether it says anything of its usage.
    pub state: UsageState,
    /// Why not.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reason: Option<UsageReason>,
    /// Its windows, in the order it first said them.
    pub windows: Vec<UsageWindow>,
    /// When it last said one (the moment of the answer, before it said any).
    pub checked_at: Timestamp,
    /// How old the figure is.
    pub age_ms: Count,
    /// A window has reset since the harness said it: its figure says nothing now.
    pub stale: bool,
}

/// `_ai.localix/usage/list`'s and `_ai.localix/usage/refresh`'s result: only the harnesses the
/// device may see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct UsageListResult {
    /// Each harness's usage.
    pub usage: Vec<HarnessUsage>,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

/// `_ai.localix/usage/changed`: a harness's usage reads differently now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct UsageChanged {
    /// Each harness's usage.
    pub usage: Vec<HarnessUsage>,
}

crate::wire::objects!(UsageWindow, HarnessUsage, UsageListResult, UsageChanged,);

//! A harness as resolving leaves it: what a client may learn, whether it can run and why, and
//! the exact argv and environment to start it with.

use std::collections::BTreeMap;

use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind};
use localixd_harness::definition::{Argv, Description, HttpsUrl, Icon, Line, Mode, Name, Version};
use localixd_harness::rules::{LimitRules, SubagentRules};
use serde::Serialize;

/// What a client may learn about a harness: a name to show and an icon, nothing to branch on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HarnessInfo {
    /// Its id.
    pub id: localixd_contracts::ids::HarnessId,
    /// Its name.
    pub name: Name,
    /// What it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<Description>,
    /// Its icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
}

/// Whether a harness can run here, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum HarnessState {
    /// It runs.
    Ready,
    /// It runs, older than it was tested with.
    Outdated {
        /// The command.
        command: String,
        /// The version found.
        found: Version,
        /// The version it was tested with.
        tested: Version,
    },
    /// Its command is not found.
    Missing {
        /// The command.
        command: String,
    },
    /// It answered a start with an ACP version other than v2 (D3), learned at a start.
    Unsupported {
        /// The version it speaks.
        protocol: u32,
    },
}

impl HarnessState {
    /// The kind a client sees.
    #[must_use]
    pub fn kind(&self) -> HarnessStateKind {
        match self {
            Self::Ready => HarnessStateKind::Ready,
            Self::Outdated { .. } => HarnessStateKind::Outdated,
            Self::Missing { .. } => HarnessStateKind::Missing,
            Self::Unsupported { .. } => HarnessStateKind::Unsupported,
        }
    }
}

/// The command that decided a harness's state, with the version found and the hints for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[expect(
    missing_docs,
    reason = "each hint is the requirement's field of the same name"
)]
pub struct CheckedCommand {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested: Option<Version>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<Line>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<Line>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<HttpsUrl>,
}

/// A definition checked against this machine: the exact argv and environment to start it with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedHarness {
    /// What a client may learn.
    pub info: HarnessInfo,
    /// Whether it can run.
    pub state: HarnessState,
    /// Its argv.
    pub argv: Argv,
    /// Its whole environment.
    pub env: BTreeMap<String, String>,
    /// The variables of [`env`](Self::env) its definition sets itself (`env`, and `bind`'s
    /// paths): what a terminal sign-in adds to the harness's command (S3); never the daemon's
    /// environment it passes.
    #[serde(skip)]
    pub set_env: BTreeMap<String, String>,
    /// What a person needs to make it run; absent when it needs no command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<CheckedCommand>,
    /// Where it comes from; absent when the caller does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<HarnessSource>,
    /// Whether `_ai.localix/harnesses/remove` takes it away (`merge::Sourced`); the daemon's to
    /// tell a client, not part of `localixd harnesses --json`.
    #[serde(skip)]
    pub removable: bool,
    /// How it marks its subagents' work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagents: Option<SubagentRules>,
    /// How it says a plan window's use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<LimitRules>,
    /// The mode values under which its agent acts without asking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unguarded_modes: Option<Vec<Mode>>,
    /// The absolute folder it keeps its sessions in, watched for outside sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sessions_dir: Option<String>,
}

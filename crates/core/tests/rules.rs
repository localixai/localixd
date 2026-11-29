//! What a harness's definition says the sessions read by path, through the whole core (the
//! usage rig, `usage/rig.rs`, with `alpha` given rules and `beta` none):
//!
//! - `approvals`: `ai.localix/approvals: false` on each unguarded value of a mode option,
//!   wherever the daemon presents a session's options;
//! - `subagents`: `ai.localix/subagent` on an update made by or launching a subagent, read in the
//!   update and in the `_meta` it came with, none of which crosses (D4);
//! - `props`: any update against a model of the rules' reading (V1).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "rules/approvals.rs"]
mod approvals;
#[path = "rules/props.rs"]
mod props;
#[path = "usage/rig.rs"]
#[allow(
    dead_code,
    reason = "shared with the usage target, each using part of it"
)]
mod rig;
#[path = "rules/subagents.rs"]
mod subagents;

use std::collections::{BTreeMap, BTreeSet};

use localixd_core::sessions::{Match, Rules, Subagents};

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn matching(field: &[&str], is: &[&str]) -> Match {
    Match {
        field: path(field),
        is: is.iter().map(|value| (*value).to_owned()).collect(),
    }
}

/// `alpha`'s rules: `yolo` is unguarded; a subagent's parent at `_meta.vendor.parent`, a launch
/// by `rawInput.tool` `spawn` named at `rawInput.agent`, a report by `rawInput.tool` `report`
/// at `rawInput.text`, a background launch by `rawOutput.status` `background`.
pub(crate) fn rules() -> BTreeMap<localixd_contracts::ids::HarnessId, Rules> {
    let subagents = Subagents {
        parent: path(&["_meta", "vendor", "parent"]),
        launch: matching(&["rawInput", "tool"], &["spawn"]),
        name: Some(path(&["rawInput", "agent"])),
        report: Some((
            matching(&["rawInput", "tool"], &["report"]),
            path(&["rawInput", "text"]),
        )),
        background: Some(matching(&["rawOutput", "status"], &["background"])),
    };
    let rules = Rules {
        unguarded: BTreeSet::from(["yolo".to_owned()]),
        subagents: Some(subagents),
    };
    BTreeMap::from([(rig::id("alpha"), rules)])
}

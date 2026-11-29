//! The harnesses of the fixture's core and the grants its clients are given.

use std::collections::BTreeMap;

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_core::{HarnessEntry, Launch};

pub(crate) fn harness(id: &str) -> HarnessEntry {
    let id = HarnessId::try_from(id.to_owned()).unwrap();
    HarnessEntry {
        summary: HarnessSummary {
            name: id.to_string(),
            id,
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: Some(Launch {
            argv: vec!["fake".to_owned()],
            env: BTreeMap::new(),
        }),
        sessions_dir: None,
        checked: localixd_core::Checked::default(),
    }
}

/// The person at the machine: everything, devices too.
pub(crate) fn owner() -> DeviceGrant {
    DeviceGrant::owner()
}

/// The device `phone`, with these decisions (any other refused) and scopes.
pub(crate) fn device(
    decisions: &[(Capability, Decision)],
    folders: Option<Vec<String>>,
    harnesses: Option<Vec<&str>>,
) -> DeviceGrant {
    let decisions = decisions.iter().fold(
        Decisions::all(Decision::Deny),
        |all, (capability, decision)| all.with(*capability, *decision),
    );
    DeviceGrant {
        device: DeviceId::try_from("phone".to_owned()).unwrap(),
        name: "phone".to_owned(),
        decisions,
        folders,
        harnesses: harnesses.map(|list| {
            list.iter()
                .map(|id| HarnessId::try_from((*id).to_owned()).unwrap())
                .collect()
        }),
    }
}

/// The built-in `chat` profile's capabilities, in these scopes.
pub(crate) fn chat(folders: Option<Vec<String>>, harnesses: Option<Vec<&str>>) -> DeviceGrant {
    use Capability::{
        FilesRead, SessionsApprove, SessionsCancel, SessionsPrompt, SessionsRead, SessionsStart,
        UsageRead,
    };
    let allowed = [
        SessionsRead,
        SessionsPrompt,
        SessionsApprove,
        SessionsCancel,
        SessionsStart,
        FilesRead,
        UsageRead,
    ]
    .map(|capability| (capability, Decision::Allow));
    device(&allowed, folders, harnesses)
}

/// `chat`, but a session's start is asked of the owner.
pub(crate) fn asks_to_start() -> DeviceGrant {
    let mut grant = chat(None, None);
    grant.decisions = grant
        .decisions
        .with(Capability::SessionsStart, Decision::Ask);
    grant
}

//! The fake world's machine: no files and no repositories, so a files or git call fails as the
//! machine failing would (the client is answered `-32603`); its facts are fixed, so a
//! `_ai.localix/machine/info` is answered the same in every run of a seed. Its harnesses are
//! installed by their absolute paths (so their folders are followed), and a check of them finds
//! one more since the boot: `found`, its sessions in a folder of its own.

use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::ext::machine::MachineName;
use localixd_contracts::frame::AskId;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::wire::Count;
use localixd_core::{
    FilesFailure, GitAnswer, GitFailure, HarnessEntry, Input, Launch, MachineFacts, ReadAnswer,
};

/// A files call's answer: the fake machine has no files.
pub(crate) fn files(ask: AskId) -> Input {
    let failed = FilesFailure::Failed("the simulation has no files".to_owned());
    Input::Read(ask, ReadAnswer::Files(Err(failed)))
}

/// A git call's answer: the fake machine has no repositories.
pub(crate) fn git(ask: AskId) -> Input {
    let failed = GitFailure::Failed("the simulation has no repositories".to_owned());
    Input::Git(ask, GitAnswer::Ended(Err(failed)))
}

/// The machine's facts; none when its name does not parse (it does).
pub(crate) fn facts(ask: AskId) -> Option<Input> {
    let name = MachineName::try_from("Simulated".to_owned()).ok()?;
    let facts = MachineFacts {
        os: "linux".to_owned(),
        os_name: None,
        kernel: "6.8.0".to_owned(),
        arch: "x64".to_owned(),
        name,
        hostname: "simulated".to_owned(),
        cpus: Count::constant::<4>(),
        memory: Count::constant::<{ 16 * 1024 * 1024 * 1024 }>(),
    };
    Some(Input::Read(ask, ReadAnswer::Machine(Box::new(facts))))
}

/// The boot's harnesses as installed here: each command at `/fake/bin/<argv0>`.
#[must_use]
pub(crate) fn installed(mut harnesses: Vec<HarnessEntry>) -> Vec<HarnessEntry> {
    for entry in &mut harnesses {
        let command = entry.launch.as_ref().and_then(|launch| launch.argv.first());
        entry.checked.command = command.map(|command| format!("/fake/bin/{command}"));
    }
    harnesses
}

/// A check of the harnesses: the boot's, and `found`, installed since in a folder of its own.
pub(crate) fn harnesses(ask: AskId) -> Input {
    let mut found = installed(crate::boot(0).harnesses);
    if let Ok(id) = HarnessId::try_from("found".to_owned()) {
        found.push(HarnessEntry {
            summary: HarnessSummary {
                id,
                name: "Found".to_owned(),
                description: None,
                icon: None,
                state: HarnessStateKind::Ready,
                source: Some(HarnessSource::Detected),
            },
            launch: Some(Launch {
                argv: vec!["fake-agent".to_owned()],
                env: std::collections::BTreeMap::new(),
            }),
            sessions_dir: Some("/sessions/found".to_owned()),
            checked: localixd_core::Checked {
                command: Some("/fake/found/bin/fake-agent".to_owned()),
                ..localixd_core::Checked::default()
            },
        });
    }
    Input::Read(ask, ReadAnswer::Harnesses(Ok(found)))
}

/// A change of the harnesses on the simulation's machine: it reaches no registry, so the change
/// fails as an offline one does.
pub(crate) fn change(ask: AskId) -> Input {
    let failed =
        localixd_core::ChangeFailure::Failed("the simulation reaches no registry".to_owned());
    Input::Read(ask, ReadAnswer::HarnessChanged(Err(failed)))
}

/// The registry's agents on the simulation's machine: it reaches no registry.
pub(crate) fn registry(ask: AskId) -> Input {
    let why = "the simulation reaches no registry".to_owned();
    Input::Read(ask, ReadAnswer::RegistryAgents(Err(why)))
}

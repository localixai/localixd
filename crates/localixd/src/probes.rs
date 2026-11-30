//! The versions the harnesses' commands printed (`<command> --version` and the like), kept by the
//! file each command is: its real path, device, inode, size and modification time. A check asks a
//! command again only when that file changed (an upgrade, a reinstall, another one earlier on
//! PATH), so checking the harnesses again after a change runs no process for those that stayed.
//! A probe that printed no version is kept as such until its file changes. What a check did not
//! ask is let go, so the kept probes are only those of the harnesses there are.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use localixd_config::probe::{VERSION_TIMEOUT_MS, version_in};
use localixd_files::bounded::READ_DEADLINE;
use localixd_harness::definition::Version;
use localixd_process::{Ended, Exit, Program, Run};

/// A probe: the command's path and its arguments.
pub type Ask = (String, Vec<String>);

/// What a command's file is, to tell whether it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    real: PathBuf,
    dev: u64,
    ino: u64,
    size: u64,
    modified: (i64, i64),
}

/// The probes made, by what they asked.
#[derive(Debug, Default)]
pub struct Probes {
    seen: BTreeMap<Ask, (Stamp, Option<Version>)>,
}

impl Probes {
    /// The version each of `asks` printed: those whose file is unchanged as kept, the others
    /// asked now, all at once, each by its own deadline. Only `asks` stay kept.
    pub async fn versions(&mut self, asks: Vec<Ask>, path: &str) -> BTreeMap<Ask, Version> {
        let stamps = futures::future::join_all(asks.into_iter().map(|ask| async move {
            let program = ask.0.clone();
            let stamp = localixd_fs::bounded(READ_DEADLINE, move || Ok(stamp(Path::new(&program))))
                .await
                .ok()
                .flatten();
            (ask, stamp)
        }))
        .await;
        let mut kept = BTreeMap::new();
        let mut fresh = Vec::new();
        for (ask, stamp) in stamps {
            match (self.seen.remove(&ask), stamp) {
                (Some((was, version)), Some(now)) if was == now => {
                    kept.insert(ask, (now, version));
                }
                (_, stamp) => fresh.push((ask, stamp)),
            }
        }
        let asked = fresh.into_iter().map(|(ask, stamp)| async move {
            let version = probe(&ask, path).await;
            (ask, stamp, version)
        });
        for (ask, stamp, version) in futures::future::join_all(asked).await {
            // A file that could not be read is asked again next time.
            if let Some(stamp) = stamp {
                kept.insert(ask, (stamp, version));
            }
        }
        self.seen = kept;
        self.seen
            .iter()
            .filter_map(|(ask, (_, version))| Some((ask.clone(), version.clone()?)))
            .collect()
    }
}

/// What `program`'s file is now, links followed; none when it is not there.
fn stamp(program: &Path) -> Option<Stamp> {
    let real = std::fs::canonicalize(program).ok()?;
    let meta = std::fs::metadata(&real).ok()?;
    Some(Stamp {
        real,
        dev: meta.dev(),
        ino: meta.ino(),
        size: meta.size(),
        modified: (meta.mtime(), meta.mtime_nsec()),
    })
}

/// One probe run, by its deadline: the version it printed.
async fn probe((program, args): &Ask, path: &str) -> Option<Version> {
    let run = Run::new(Program::new(program).args(args).env([("PATH", path)]))
        .deadline(Duration::from_millis(VERSION_TIMEOUT_MS));
    let printed = localixd_process::run(&run).await.ok()?;
    let code = match printed.ended {
        Ended::Exit(Exit::Code(code)) => code,
        Ended::Exit(Exit::Signal(_)) | Ended::TimedOut => return None,
    };
    version_in(&String::from_utf8_lossy(&printed.stdout), code)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::Probes;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_command_is_asked_again_only_once_its_file_changed() {
        let folder = tempfile::tempdir().unwrap();
        let count = folder.path().join("count");
        let program = folder.path().join("agent");
        let write = |version: &str| {
            let script = format!(
                "#!/bin/sh\necho x >> '{}'\necho 'agent {version}'\n",
                count.display()
            );
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let runs = || {
            std::fs::read_to_string(&count)
                .unwrap_or_default()
                .lines()
                .count()
        };
        write("1.0.0");
        let ask = (program.display().to_string(), vec!["--version".to_owned()]);
        let mut probes = Probes::default();
        let said = |found: &std::collections::BTreeMap<super::Ask, _>| {
            found.get(&ask).map(ToString::to_string)
        };
        let first = probes.versions(vec![ask.clone()], "/usr/bin:/bin").await;
        let again = probes.versions(vec![ask.clone()], "/usr/bin:/bin").await;
        assert_eq!(
            (said(&first), said(&again), runs()),
            (Some("1.0.0".to_owned()), Some("1.0.0".to_owned()), 1)
        );
        write("1.0.10");
        let upgraded = probes.versions(vec![ask.clone()], "/usr/bin:/bin").await;
        assert_eq!((said(&upgraded), runs()), (Some("1.0.10".to_owned()), 2));
        assert_eq!(probes.versions(vec![], "/usr/bin:/bin").await.len(), 0);
        assert_eq!(probes.seen.len(), 0, "what was not asked is let go");
    }
}

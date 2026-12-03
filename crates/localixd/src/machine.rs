//! The shell's half of `_ai.localix/machine/info`: what this machine is, read anew at each ask, as
//! the person may have renamed it since; the system's own name alone is read once a run, as it does
//! not change while the daemon runs. Each fact is read from the system's own source: on Linux
//! `/proc` (`kernel/osrelease`, `kernel/hostname`, `stat`, `meminfo`), elsewhere `sysctl`
//! (`kern.osrelease`, `kern.hostname`, `hw.ncpu`, `hw.memsize`). No `unsafe` (P5): file reads off
//! the async threads (`localixd-fs`) and bounded runs (`localixd-process`). What the files and
//! commands say is read by [`system`] and [`name`], which do no I/O.

pub mod name;
pub mod system;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use localixd_contracts::wire::{Count, MAX_SAFE};
use localixd_core::MachineFacts;
use localixd_files::bounded::READ_DEADLINE;
use localixd_process::{Ended, Exit, Program, Run};
use tokio::sync::{OnceCell, watch};

use name::Own;

/// How long asking the system may take before the next source is asked.
const ASK_DEADLINE: Duration = Duration::from_secs(2);

/// How much of a system file or a command's output is read: each is a few lines; `/proc/stat`
/// lists its processors first, so this holds a thousand of them.
const READ_BYTES: usize = 64 * 1024;

/// Where the system's own commands are: they are asked by name on these folders alone, never on
/// the person's `PATH`, so no program of theirs answers for the system.
const SYSTEM_PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";

/// The system's own name and version, read once a run.
static OS_NAME: OnceCell<Option<String>> = OnceCell::const_new();

/// The last name the system gave this machine: a later ask that does not answer in time (a busy
/// machine) keeps it, so the name a client shows does not flip to the plain one and back.
static LAST_OWN: std::sync::LazyLock<watch::Sender<Option<String>>> =
    std::sync::LazyLock::new(|| watch::Sender::new(None));

/// The kernel, the host, the processors and the memory, as the system said them.
#[derive(Debug, Default)]
struct Read {
    kernel: String,
    hostname: String,
    cpus: Option<u64>,
    memory: Option<u64>,
}

/// This machine's facts now; `None` only when no name could be made, which the plain names
/// always are (`name::machine_name`).
pub async fn facts() -> Option<MachineFacts> {
    let platform = system::node_os(std::env::consts::OS);
    let os_name = OS_NAME.get_or_init(|| os_name(platform)).await.clone();
    let (read, asked) = tokio::join!(read_system(platform), own_name(platform));
    let own = remember(&LAST_OWN, asked);
    let name = name::machine_name(platform, own.as_deref(), &read.hostname)?;
    // A count the system did not say: as many processors as this process may use, no memory.
    let cpus = read.cpus.unwrap_or_else(|| {
        let usable = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        u64::try_from(usable).unwrap_or(1)
    });
    Some(MachineFacts {
        os: platform.to_owned(),
        os_name,
        kernel: read.kernel,
        arch: system::node_arch(std::env::consts::ARCH).to_owned(),
        name,
        hostname: read.hostname,
        cpus: count(cpus),
        memory: count(read.memory.unwrap_or(0)),
    })
}

/// The system's own name and version from its file.
async fn os_name(platform: &str) -> Option<String> {
    let text = file(system::os_name_file(platform)?).await?;
    system::os_name(platform, &text)
}

/// The kernel, the host, the processors and the memory: `/proc` on Linux, `sysctl` elsewhere.
async fn read_system(platform: &str) -> Read {
    if platform == "linux" {
        let (kernel, hostname, stat, meminfo) = tokio::join!(
            file("/proc/sys/kernel/osrelease"),
            file("/proc/sys/kernel/hostname"),
            file("/proc/stat"),
            file("/proc/meminfo"),
        );
        let line = |text: Option<String>| text.map(|text| text.trim().to_owned());
        return Read {
            kernel: line(kernel).unwrap_or_default(),
            hostname: line(hostname).unwrap_or_default(),
            cpus: stat
                .as_deref()
                .map(system::online_cpus)
                .filter(|cpus| *cpus > 0),
            memory: meminfo.as_deref().and_then(system::mem_total),
        };
    }
    let mut argv = vec!["sysctl", "-n"];
    argv.extend(system::sysctl_keys(platform));
    let Some(out) = ask(&argv).await else {
        return Read::default();
    };
    let said = system::sysctl(&out);
    Read {
        kernel: said.kernel.unwrap_or_default(),
        hostname: said.hostname.unwrap_or_default(),
        cpus: said.cpus,
        memory: said.memory,
    }
}

/// The name the machine's person gave it, where its system keeps one. A variable is never read
/// here: the environment is read once at start (`clippy.toml`), and the one system that keeps
/// the name there (Windows) is not one the daemon builds for (`localixd-process` is Unix's).
async fn own_name(platform: &str) -> Option<String> {
    let source = name::own_source(platform)?;
    let answered = match source {
        Own::Run(argv) => ask(argv).await?,
        Own::Read(path) => file(path).await?,
        Own::Env(_) => return None,
    };
    name::own_name(source, &answered).map(str::to_owned)
}

/// The name the system gave now, or else the last one it gave: a fact read before stands until the
/// system says another.
fn remember(last: &watch::Sender<Option<String>>, asked: Option<String>) -> Option<String> {
    if asked.is_some() {
        last.send_replace(asked.clone());
        return asked;
    }
    last.borrow().clone()
}

/// What one of the system's commands printed, when it ended well within [`ASK_DEADLINE`].
async fn ask(argv: &[&str]) -> Option<String> {
    let (file, rest) = argv.split_first()?;
    let program = Program::new(file).args(rest).env([("PATH", SYSTEM_PATH)]);
    let run = Run::new(program).limit(READ_BYTES).deadline(ASK_DEADLINE);
    let output = localixd_process::run(&run).await.ok()?;
    matches!(output.ended, Ended::Exit(Exit::Code(0)))
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A system file's start, when it is read within the files' deadline.
async fn file(path: &'static str) -> Option<String> {
    let path = PathBuf::from(path);
    localixd_fs::bounded(READ_DEADLINE, move || {
        Ok(localixd_fs::view::head(&path, READ_BYTES))
    })
    .await
    .ok()
    .flatten()
}

/// `value` as the wire's count, held to what a JavaScript number holds.
fn count(value: u64) -> Count {
    Count::new(value.min(MAX_SAFE)).unwrap_or(Count::constant::<MAX_SAFE>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn this_machine_says_what_it_is() {
        let read = facts().await.unwrap();
        assert!(
            ["darwin", "linux"].contains(&read.os.as_str()),
            "{}",
            read.os
        );
        assert!(
            ["arm64", "x64"].contains(&read.arch.as_str()),
            "{}",
            read.arch
        );
        assert!(!read.kernel.is_empty() && !read.hostname.is_empty());
        assert!(read.cpus.get() > 0 && read.memory.get() > 1024 * 1024);
        assert!(read.os_name.is_some());
        // Read again, the same machine: once the system has named it, a busy ask keeps that name.
        // (A first ask a loaded machine did not answer in time gave the plain name; the next one
        // may name it, which is not a change of machine.)
        if LAST_OWN.borrow().is_some() {
            assert_eq!(facts().await.map(|again| again.name), Some(read.name));
        }
    }

    #[test]
    fn a_name_the_system_gave_stands_when_a_later_ask_does_not_answer() {
        let last = watch::Sender::new(None);
        assert_eq!(remember(&last, None), None);
        assert_eq!(
            remember(&last, Some("Ana's Mac".into())),
            Some("Ana's Mac".into())
        );
        assert_eq!(remember(&last, None), Some("Ana's Mac".into()));
        assert_eq!(
            remember(&last, Some("Workshop".into())),
            Some("Workshop".into())
        );
        assert_eq!(remember(&last, None), Some("Workshop".into()));
    }
}

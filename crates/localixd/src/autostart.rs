//! `localixd acp` reaching the one shared `serve` of its folder: the one that answers on the
//! socket, else one it starts. The start is detached (`localixd_process::detach`: its own process
//! group, no input, its log in `daemon.log`, 0600 and bounded, S4, S6), so closing the editor that
//! started it ends neither the daemon nor a turn running in it (D6). The new `serve` says one
//! line on its output once it holds the socket and listens ([`SERVING`]), or, when another one
//! won the claim, that one is running ([`RUNNING`]) and it exits 0; `acp` waits for that line
//! with one deadline (E5) and bridges either way. When the folder cannot hold a socket, the start
//! fails, the line is late or another, `acp` serves in its own process as `--embedded` does, and
//! says why in its log.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use localixd_core::{Level, Log};
use localixd_process::{FirstLine, Program};
use localixd_transport::{CLIENT_MESSAGE_BYTES, Lines, Pid, Socket};

use crate::log::Logger;

/// The start of the line a `serve` says once it listens: `<this><socket> (pid <n>)`.
pub const SERVING: &str = "localixd: serving on ";

/// The start of the line a `serve` says when another one holds its folder.
pub const RUNNING: &str = "localixd: already running on ";

/// Set in the environment of a `serve` that `acp` started: it widens its `PATH` from the login
/// shell (`crate::login_path`) and takes the variable out of what it passes on.
pub const DETACHED: &str = "LOCALIXD_DETACHED";

/// The log a detached `serve` writes when `LOCALIXD_LOG_FILE` names none, in its folder.
pub const DAEMON_LOG: &str = "daemon.log";

/// How long a started `serve` may take to say it listens: the login shell's deadline and the
/// harnesses' version probes (each with its own deadline, all at once), with room to spare.
const READY_WITHIN: Duration = Duration::from_secs(20);

/// Why no `serve` was started.
#[derive(Debug, thiserror::Error)]
pub enum NotStarted {
    /// The folder's socket path is longer than a socket's may be.
    #[error("{} is too long for a socket", .0.display())]
    SocketPath(PathBuf),
    /// This program's file is not known.
    #[error("this program's file is unknown: {0}")]
    Program(#[source] std::io::Error),
    /// The log could not be opened.
    #[error("{}: {source}", path.display())]
    Log {
        /// The log.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// It could not be started, or its output not read.
    #[error(transparent)]
    Process(#[from] localixd_process::ProcessError),
    /// It ended, or closed its output, without saying it listens.
    #[error("serve ended before it said it listens (its log: {})", .0.display())]
    Ended(PathBuf),
    /// It said nothing within [`READY_WITHIN`].
    #[error("serve did not say it listens within {READY_WITHIN:?}")]
    Late,
    /// It said something else.
    #[error("serve said {0:?}")]
    Said(String),
}

/// The `serve` reached on `socket`: the one that answers, else one started; none when neither,
/// said in the log, and `acp` serves on its own.
pub async fn reach(
    home: &Path,
    socket: &Path,
    env: &BTreeMap<String, String>,
    log: Logger,
) -> Option<Lines> {
    if let Ok(daemon) = Socket::connect(socket, CLIENT_MESSAGE_BYTES).await {
        return Some(daemon);
    }
    let said = match start(home, socket, env).await {
        Ok(said) => said,
        Err(why) => {
            log.write(&Log::new(Level::Warn, "serve.not_started").with("reason", why));
            return None;
        }
    };
    let event = if said.starts_with(RUNNING) {
        "serve.joined"
    } else {
        "serve.started"
    };
    log.write(&Log::new(Level::Info, event).with("said", &said));
    match Socket::connect(socket, CLIENT_MESSAGE_BYTES).await {
        Ok(daemon) => Some(daemon),
        Err(error) => {
            log.write(&Log::new(Level::Warn, "serve.unreachable").with("error", error));
            None
        }
    }
}

/// Starts `serve` detached and waits for its line.
async fn start(
    home: &Path,
    socket: &Path,
    env: &BTreeMap<String, String>,
) -> Result<String, NotStarted> {
    if !Socket::fits(socket) {
        return Err(NotStarted::SocketPath(socket.to_owned()));
    }
    let file = crate::watch::program_file(env).map_err(NotStarted::Program)?;
    let mut passed = env.clone();
    passed.insert(DETACHED.to_owned(), "1".to_owned());
    let log = passed
        .entry("LOCALIXD_LOG_FILE".to_owned())
        .or_insert_with(|| home.join(DAEMON_LOG).to_string_lossy().into_owned())
        .clone();
    let log = PathBuf::from(log);
    // What is not a log line (a panic's message) goes to the same file.
    let errors = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&log)
        .map_err(|source| NotStarted::Log {
            path: log.clone(),
            source,
        })?;
    let program = Program::new(file)
        .args(["serve"])
        .env(passed.iter())
        .cwd(home);
    let started = localixd_process::detach(&program, errors).await?;
    match started.first_line(READY_WITHIN).await? {
        FirstLine::Said(line) if line.starts_with(SERVING) || line.starts_with(RUNNING) => Ok(line),
        FirstLine::Said(line) => Err(NotStarted::Said(line)),
        FirstLine::Closed => Err(NotStarted::Ended(log)),
        FirstLine::Late => Err(NotStarted::Late),
    }
}

/// Says on stdout that this `serve` listens on `socket`, for the `acp` that started it.
pub fn say_serving(socket: &Path) {
    say(SERVING, socket, Some(std::process::id()));
}

/// Says on stdout that the `serve` with `pid` holds `socket`.
pub fn say_running(socket: &Path, pid: Option<u32>) {
    say(RUNNING, socket, pid);
}

fn say(what: &str, socket: &Path, pid: Option<u32>) {
    let line = format!("{what}{} ({})\n", socket.display(), Pid(pid));
    let mut stdout = std::io::stdout();
    // Whoever started it may be gone: nothing more can be said then.
    let said = std::io::Write::write_all(&mut stdout, line.as_bytes())
        .and_then(|()| std::io::Write::flush(&mut stdout));
    drop(said);
}

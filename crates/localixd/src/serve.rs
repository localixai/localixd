//! The commands that run the daemon: `serve` on the Unix socket, `acp --embedded` on this process's
//! stdio, and `acp`, which carries its stdio to a running `serve` line for frame and serves in this
//! process when none runs. Each assembles the core and its adapters and runs the shell until the
//! core says exit.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::{HarnessFacts, Store};
use localixd_core::{Boot, Core, HarnessEntry, Input, Level, Log};
use localixd_store::SqliteStore;
use localixd_transport::{CLIENT_MESSAGE_BYTES, Socket, Tcp};
use tokio::sync::mpsc;

use crate::access::AccessFile;
use crate::adapters::{Accepted, Adapters, Mailbox};
use crate::boot::{self, BootError};
use crate::git::GitShell;
use crate::log::Logger;
use crate::shell::{self, MAILBOX, Mail};
use crate::store::StoreLink;
use crate::watch::AccessFollow;

/// Why a run of the daemon ended in failure.
#[derive(Debug, thiserror::Error)]
enum RunError {
    #[error(transparent)]
    Boot(#[from] BootError),
    #[error(transparent)]
    Transport(#[from] localixd_transport::TransportError),
    #[error("the bridge to `localixd serve`: {0}")]
    Bridge(#[source] std::io::Error),
    #[error("the runtime: {0}")]
    Runtime(#[source] std::io::Error),
    #[error("{0}")]
    Link(String),
}

/// The ways the daemon runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `serve`: on the Unix socket until SIGTERM or SIGINT.
    Serve,
    /// `acp --embedded`: on stdio until its input closes.
    Embedded,
    /// `acp`: through a running `serve`, else as `Embedded`.
    Acp,
}

/// Runs the daemon in `mode`; its exit code.
pub fn run(mode: Mode) -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(RunError::Runtime);
    let outcome = runtime.and_then(|runtime| {
        let outcome = runtime.block_on(daemon(mode, &env));
        // Tasks still reading a closed stdin, or a socket nobody uses, are not waited for.
        runtime.shutdown_background();
        outcome
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let said = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!("localixd: {error}\n"),
            );
            drop(said);
            ExitCode::from(1)
        }
    }
}

/// The daemon's log; only `serve` keeps `access.log`.
fn logger(mode: Mode, env: &BTreeMap<String, String>, home: &Path) -> Logger {
    match mode {
        Mode::Serve => Logger::from_settings(env).with_access_log(home),
        Mode::Embedded | Mode::Acp => Logger::from_settings(env),
    }
}

async fn daemon(mode: Mode, env: &BTreeMap<String, String>) -> Result<(), RunError> {
    let home = boot::home(env)?;
    let socket = home.join("daemon.sock");
    if mode == Mode::Acp && tokio::net::UnixStream::connect(&socket).await.is_ok() {
        return bridge(&socket).await;
    }
    let log = logger(mode, env, &home);
    // Read with access, in every mode that serves: made when missing.
    let owner = crate::listen::owner_token(&home, log).map_err(RunError::Link)?;
    let started = boot::boot(&home, env).await?;
    let access = AccessFile::read(&home, env)?;
    let store = SqliteStore::open(&home.join("daemon.db")).map_err(BootError::from)?;
    let started = Boot {
        access: access.settings(&home),
        facts: remembered(&store, &started.harnesses, log),
        ..started
    };
    let (send, mailbox) = mpsc::channel(MAILBOX);
    // The socket first: a second `serve` of this folder refuses before it dials a link.
    let claimed = match mode {
        Mode::Serve => Some(Socket::claim(&socket).await?),
        Mode::Embedded | Mode::Acp => None,
    };
    let mut adapters = Adapters::new(send.clone(), StoreLink::start(store, send.clone()), log);
    // Only `serve` keeps the link, the invites and the devices' files.
    let link = if claimed.is_some() {
        let (link, keeper) = crate::link::serve(&home, env, log, send.clone(), started.seed)
            .await
            .map_err(RunError::Link)?;
        adapters.serve_devices(keeper);
        Some(link)
    } else {
        None
    };
    let follow = AccessFollow {
        home: home.clone(),
        env: env.clone(),
        log,
        link: link.clone(),
        serve: claimed.is_some(),
    };
    adapters.follow_access(follow).await;
    adapters.serve_git(GitShell::new(&home, env));
    let catalog = crate::catalog::Catalog::new(home.clone(), env.clone(), log);
    adapters.serve_harnesses(catalog);
    // What an earlier daemon of this folder left is stopped; this one's groups are kept (S3).
    adapters.keep_groups(crate::groups::Keeper::start(&home, log));
    let listening = if let Some(claimed) = claimed {
        Some(listeners((&home, env, log), owner, send.clone(), claimed).await?)
    } else {
        let stdio = Accepted {
            lines: localixd_transport::stdio(CLIENT_MESSAGE_BYTES),
            grant: access.local(),
            ends_daemon: true,
            revoke: None,
            listener: false,
        };
        drop(send.send(Mail::Open(stdio)).await);
        None
    };
    let signals = tokio::spawn(shut_down_on_signal(send));
    shell::run(Core::new(started), mailbox, &mut adapters).await;
    adapters.flush().await;
    signals.abort();
    if let Some(link) = link {
        link.stop().await;
    }
    if let Some(listening) = listening {
        // Stopping the accept tasks drops the socket, which removes its file.
        listening.stop().await;
    }
    Ok(())
}

/// What earlier runs learned of each harness, read once at boot; a harness whose facts cannot be
/// read starts with none, said in the log.
fn remembered(
    store: &SqliteStore,
    harnesses: &[HarnessEntry],
    log: Logger,
) -> BTreeMap<HarnessId, HarnessFacts> {
    let mut facts = BTreeMap::new();
    for harness in harnesses.iter().map(|entry| &entry.summary.id) {
        match Store::facts(store, harness) {
            Ok(known) => {
                facts.insert(harness.clone(), known);
            }
            Err(error) => log.write(
                &Log::new(Level::Warn, "store.facts_unread")
                    .with("harness", harness.as_str())
                    .with("error", error),
            ),
        }
    }
    facts
}

/// `serve`'s listeners: the socket it claimed, and the TCP port `daemon.toml` sets (taken after
/// the socket, so a second `serve` is refused first); the owner's token made on first use.
async fn listeners(
    (home, env, log): (&Path, &BTreeMap<String, String>, Logger),
    owner: String,
    mailbox: Mailbox,
    socket: Socket,
) -> Result<crate::listen::Listening, RunError> {
    let path = home.join("daemon.toml");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => return Err(BootError::Read { path, source }.into()),
    };
    let settings = localixd_config::daemon::DaemonSettings::parse(&text)
        .map_err(|source| BootError::Config { path, source })?;
    let tcp = match &settings.listen.tcp {
        Some(tcp) => Some(Tcp::bind(&tcp.hostname, tcp.port).await?),
        None => None,
    };
    log.write(&Log::new(Level::Info, "socket.listening").with("path", socket.path().display()));
    if let Some(tcp) = &tcp {
        let port = tcp.port().unwrap_or(0);
        log.write(&Log::new(Level::Info, "tcp.listening").with("port", port));
    }
    let setup = crate::listen::ListenSetup {
        home: home.to_owned(),
        env: env.clone(),
        log,
        mailbox,
        allowed: settings
            .listen
            .allowed_origins
            .iter()
            .map(ToString::to_string)
            .collect(),
        owner,
    };
    Ok(crate::listen::start(socket, tcp, &setup))
}

/// SIGTERM or SIGINT ends the daemon as its input closing would.
async fn shut_down_on_signal(mailbox: Mailbox) {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        return;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    drop(mailbox.send(Mail::Input(Input::Shutdown)).await);
}

/// Carries this process's stdio to the `serve` on `socket` (`crate::bridge`).
async fn bridge(socket: &Path) -> Result<(), RunError> {
    let daemon = Socket::connect(socket, CLIENT_MESSAGE_BYTES).await?;
    let stdio = localixd_transport::stdio(CLIENT_MESSAGE_BYTES);
    crate::bridge::carry(stdio, daemon)
        .await
        .map_err(RunError::Bridge)
}

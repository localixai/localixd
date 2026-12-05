//! The commands that run the daemon: `serve` on the Unix socket, `acp --embedded` on this process's
//! stdio, and `acp`, which carries its stdio to the folder's `serve` line for frame, starting one
//! when none runs (`crate::autostart`), and serves in this process when none can be reached. Each
//! assembles the core and its adapters and runs the shell until the core says exit. A `serve` that
//! finds its folder held says so and exits 0 (one `serve` a folder, S4); one that holds it
//! follows its own program and retires when it is replaced (`crate::watch::BinaryFollow`).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use localixd_config::daemon::{DaemonSettings, ListenFlags, ListenPlan, Unprotected};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::{HarnessFacts, Store};
use localixd_core::{Boot, Core, HarnessEntry, Input, Level, Log};
use localixd_store::SqliteStore;
use localixd_transport::{CLIENT_MESSAGE_BYTES, Holder, Lines, Socket, TransportError};
use tokio::sync::mpsc;

use crate::access::AccessFile;
use crate::adapters::{Accepted, Adapters, Mailbox};
use crate::boot::{self, BootError};
use crate::git::GitShell;
use crate::listen::{ListenSetup, Listening};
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
    Transport(#[from] TransportError),
    #[error(transparent)]
    Unprotected(#[from] Unprotected),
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

/// Runs the daemon in `mode`, `serve` listening as `flags` and `daemon.toml` say; its exit code.
pub fn run(mode: Mode, flags: &ListenFlags) -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(RunError::Runtime);
    let outcome = runtime.and_then(|runtime| {
        let outcome = runtime.block_on(daemon(mode, &env, flags));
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

async fn daemon(
    mode: Mode,
    env: &BTreeMap<String, String>,
    flags: &ListenFlags,
) -> Result<(), RunError> {
    let home = boot::home(env)?;
    let socket = home.join("daemon.sock");
    let log = logger(mode, env, &home);
    match mode {
        Mode::Acp => {
            if let Some(daemon) = crate::autostart::reach(&home, &socket, env, log).await {
                return bridge(daemon).await;
            }
        }
        Mode::Embedded => {}
        // Before anything is read or probed: a `serve` started while one runs says which, at once.
        Mode::Serve => {
            if let Some(Holder { pid }) = Socket::holder(&socket).await? {
                crate::autostart::say_running(&socket, pid);
                return Ok(());
            }
        }
    }
    let mut env = env.clone();
    if env.remove(crate::autostart::DETACHED).is_some() && mode == Mode::Serve {
        crate::login_path::widen(&mut env, log).await;
    }
    // Last: the Node.js and the adapters the daemon installs itself (`warm`).
    crate::node::widen(&mut env, &home);
    serve(&home, &env, log, (mode == Mode::Serve).then_some(flags)).await
}

/// Claims the socket for `serve` (S4); none when another `serve` won it since, said on stdout.
async fn claim(socket: &Path) -> Result<Option<Socket>, RunError> {
    match Socket::claim(socket).await {
        Ok(claimed) => Ok(Some(claimed)),
        Err(TransportError::Running { path, pid }) => {
            crate::autostart::say_running(&path, pid);
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// Serves in this process: on the folder's socket for `serve` (given its `flags`), else on stdio.
async fn serve(
    home: &Path,
    env: &BTreeMap<String, String>,
    log: Logger,
    serving: Option<&ListenFlags>,
) -> Result<(), RunError> {
    let home = home.to_owned();
    // Read with access, in every mode that serves: made when missing.
    let owner = crate::listen::owner_token(&home, log).map_err(RunError::Link)?;
    let (settings, plan) = decided(&home, log, serving)?;
    let mut probes = crate::probes::Probes::default();
    let started = boot::boot(&home, env, &mut probes).await?;
    let access = AccessFile::read(&home, env)?;
    let store = SqliteStore::open(&home.join("daemon.db")).map_err(BootError::from)?;
    let started = Boot {
        harness_idle_ms: boot::harness_idle_ms(&settings),
        access: access.settings(&home),
        facts: remembered(&store, &started.harnesses, log),
        learn_in: boot::learn_in(&settings, env, &home),
        ..started
    };
    // The socket before the link: a second `serve` of this folder stops before it dials one.
    let claimed = if plan.is_some() {
        let Some(claimed) = claim(&home.join("daemon.sock")).await? else {
            return Ok(());
        };
        Some(claimed)
    } else {
        None
    };
    let (send, mailbox) = mpsc::channel(MAILBOX);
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
    serve_harnesses(&mut adapters, (&home, env, log), probes, &send).await;
    // What an earlier daemon of this folder left is stopped; this one's groups are kept (S3).
    adapters.keep_groups(crate::groups::Keeper::start(&home, log));
    let listening = if let (Some(claimed), Some(plan)) = (claimed, plan) {
        let setup = ListenSetup {
            home: home.clone(),
            env: env.clone(),
            log,
            mailbox: send.clone(),
            allowed: plan.origins.iter().map(ToString::to_string).collect(),
            owner,
        };
        Some(listen(claimed, &plan, &setup, &adapters).await?)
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
    if let Some(listening) = listening {
        // Stopping the accept tasks drops the socket, which removes its file: before the clients
        // are closed, so an `acp` started again at their close finds no daemon that has ended
        // and starts the next one.
        listening.stop().await;
    }
    adapters.flush().await;
    signals.abort();
    if let Some(link) = link {
        link.stop().await;
    }
    Ok(())
}

/// The harnesses checked with `probes` (what boot printed) from now on, and the core told the
/// daemon started: its first check makes the harnesses ready (`warm`) off the start's path, so a
/// first chat waits on nothing and is told as each step moves and when the harnesses change.
async fn serve_harnesses(
    adapters: &mut Adapters,
    (home, env, log): (&Path, &BTreeMap<String, String>, Logger),
    probes: crate::probes::Probes,
    mailbox: &Mailbox,
) {
    let catalog = crate::catalog::Catalog::new(home.to_owned(), env.clone(), log, probes);
    adapters.serve_harnesses(catalog);
    let path = env.get("PATH").map_or_else(Vec::new, |path| {
        (path.split(':'))
            .filter(|folder| folder.starts_with('/'))
            .map(str::to_owned)
            .collect()
    });
    drop(mailbox.send(Mail::Input(Input::Started { path })).await);
}

/// `daemon.toml` for a daemon on stdio: `acp --embedded` and `acp`'s fallback serve exactly when
/// `serve` cannot, and `serve` refuses a file it cannot read, so here such a file is said in the
/// log and the defaults are used (a harness unused for `IDLE_MS` is stopped).
fn stdio_settings(home: &Path, log: Logger) -> DaemonSettings {
    boot::daemon_settings(home).unwrap_or_else(|error| {
        log.write(
            &Log::new(Level::Warn, "daemon_toml.ignored")
                .with("file", home.join("daemon.toml").display())
                .with("error", error),
        );
        DaemonSettings::default()
    })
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

/// `daemon.toml`, and for `serve` where it listens, its `flags` over the file: decided before
/// anything starts, so protected mode refuses a port other machines reach at once.
fn decided(
    home: &Path,
    log: Logger,
    serving: Option<&ListenFlags>,
) -> Result<(DaemonSettings, Option<ListenPlan>), RunError> {
    let Some(flags) = serving else {
        return Ok((stdio_settings(home, log), None));
    };
    let settings = boot::daemon_settings(home)?;
    let plan = settings.listen.decide(flags)?;
    Ok((settings, Some(plan)))
}

/// `serve`'s listeners started as `plan` says, its program followed, and the start said.
async fn listen(
    claimed: Socket,
    plan: &ListenPlan,
    setup: &ListenSetup,
    adapters: &Adapters,
) -> Result<Listening, RunError> {
    let socket = claimed.path().to_owned();
    let listening = crate::listen::bind(claimed, plan, setup).await?;
    follow_program(adapters, &setup.env, setup.log).await;
    crate::autostart::say_serving(&socket);
    Ok(listening)
}

/// `serve` follows the file it runs from: replaced, it retires (`Input::Retire`).
async fn follow_program(adapters: &Adapters, env: &BTreeMap<String, String>, log: Logger) {
    if let Some(follow) = crate::watch::BinaryFollow::of(env) {
        let said = Log::new(Level::Info, "program.following").with("file", follow.file().display());
        log.write(&said);
        adapters.follow_binary(follow).await;
    } else {
        log.write(&Log::new(Level::Warn, "program.unfollowed"));
    }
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

/// Carries this process's stdio to the `serve` reached (`crate::bridge`).
async fn bridge(daemon: Lines) -> Result<(), RunError> {
    let stdio = localixd_transport::stdio(CLIENT_MESSAGE_BYTES);
    crate::bridge::carry(stdio, daemon)
        .await
        .map_err(RunError::Bridge)
}

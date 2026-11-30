//! The real [`Executor`]: each effect of the core carried to its adapter. A client is an ACP
//! connection served by `localixd-acp` over the lines a transport made; a harness is a process
//! group from `localixd-process` whose pipes are lines driven by `localixd-acp`; the store runs on
//! a thread of its own (async-spawn-blocking). Every outcome comes back as mail.

use std::collections::BTreeMap;

use localixd_acp::{Deliver, Inbound, Lines, Outbox, ToClient, ToHarness};
use localixd_contracts::access::DeviceGrant;
use localixd_core::{
    ClientEvent, ConnId, Effect, Ended, HarnessConn, HarnessEvent, Input, Level, Log, Spawn,
};
use localixd_process::{Launch, Launched, Program};
use localixd_transport::{HARNESS_MESSAGE_BYTES, Lines as LinePair};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

mod client;
mod harness;
mod revocations;
mod wire;

use crate::files::FilesLink;
use crate::git::GitShell;
use crate::log::Logger;
use crate::shell::{Arrived, Executor, Mail};
use crate::store::StoreLink;
use crate::watch::{AccessFollow, WatchLink};
use revocations::Revocations;

/// A client connection a listener accepted: its lines and its device's grant.
pub struct Accepted {
    /// Its lines.
    pub lines: LinePair,
    /// What its device may do.
    pub grant: DeviceGrant,
    /// Whether the daemon ends when it closes (`localixd acp --embedded`'s stdio).
    pub ends_daemon: bool,
    /// Told before the connection is closed for its device's revocation, so it closes `4403`
    /// (a link stream `revoked`, a listener's `this device was revoked`); none for stdio's.
    pub revoke: Option<oneshot::Sender<()>>,
    /// A listener's connection (the socket, the TCP port): a revocation's closes are said in
    /// `access.log` once per device, with how many closed (a link stream says its own).
    pub listener: bool,
}

impl std::fmt::Debug for Accepted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Accepted")
            .field("device", &self.grant.device)
            .finish_non_exhaustive()
    }
}

/// The shell's mailbox, as the adapters send to it.
pub type Mailbox = mpsc::Sender<Mail<Accepted>>;

/// Hands a connection's frames to the shell as the wire carried them, tagged with the
/// connection: the shell speaks its version (`crate::versions`) before the core reads them.
#[derive(Clone)]
struct ToCore<C> {
    conn: C,
    mailbox: Mailbox,
}

impl Deliver for ToCore<ConnId> {
    async fn deliver(&self, frame: Inbound) -> bool {
        let frame = Arrived::Client(self.conn, frame);
        self.mailbox.send(Mail::Frame(frame)).await.is_ok()
    }
}

impl Deliver for ToCore<HarnessConn> {
    async fn deliver(&self, frame: Inbound) -> bool {
        let frame = Arrived::Harness(self.conn, frame);
        self.mailbox.send(Mail::Frame(frame)).await.is_ok()
    }
}

/// A harness process: its connection's outbox, and the word that stops it.
struct Harness {
    outbox: Outbox<ToHarness>,
    stop: Option<oneshot::Sender<()>>,
}

/// Every adapter the shell reaches.
pub struct Adapters {
    mailbox: Mailbox,
    clients: BTreeMap<ConnId, Outbox<ToClient>>,
    /// What a revocation tells and counts ([`Executor::settled`] says it).
    revocations: Revocations,
    harnesses: BTreeMap<HarnessConn, Harness>,
    store: StoreLink,
    /// The watches: the sessions folders the core follows, and `access.toml`.
    watch: WatchLink,
    log: Logger,
    /// Each connection's ACP version, and what its translation made for the core.
    wires: wire::Wires,
    next_conn: u64,
    tasks: JoinSet<()>,
    /// The client connections' tasks, waited for when the daemon ends ([`Adapters::flush`]).
    connections: JoinSet<()>,
    /// What every git call runs with (`Adapters::serve_git`); none before it is given.
    git: Option<GitShell>,
    /// The search listings the files calls share (`crate::files`), started with git's
    /// environment (`Adapters::serve_git`); none before it is given.
    files: Option<FilesLink>,
    /// Where each harness's process group is kept for the next start (`crate::groups`).
    groups: crate::groups::Keeper,
    /// What a check of the harnesses needs (`Adapters::serve_harnesses`); none before it is
    /// given.
    catalog: Option<std::sync::Arc<crate::catalog::Catalog>>,
    /// The keeper of the devices' files (`Adapters::serve_devices`); none, as for
    /// `acp --embedded`, and every devices call says the daemon keeps none.
    devices: crate::devices::DevicesLink,
}

impl Adapters {
    /// Adapters that send their outcomes to `mailbox`.
    #[must_use]
    pub fn new(mailbox: Mailbox, store: StoreLink, log: Logger) -> Self {
        Self {
            watch: WatchLink::start(mailbox.clone()),
            devices: crate::devices::DevicesLink::new(mailbox.clone(), log),
            mailbox,
            clients: BTreeMap::new(),
            revocations: Revocations::default(),
            harnesses: BTreeMap::new(),
            store,
            log,
            wires: wire::Wires::default(),
            next_conn: 1,
            tasks: JoinSet::new(),
            connections: JoinSet::new(),
            git: None,
            files: None,
            groups: crate::groups::Keeper::default(),
            catalog: None,
        }
    }

    async fn spawn(&mut self, spawn: Spawn) {
        let conn = spawn.conn;
        let Some((program, args)) = spawn.argv.split_first() else {
            return self.not_started(conn, "an empty argv").await;
        };
        let started = Program::new(program).args(args).env(&spawn.env);
        let Launched {
            stdin,
            stdout,
            life,
        } = match localixd_process::launch(&Launch::new(started)).await {
            Ok(launched) => launched,
            Err(error) => return self.not_started(conn, &error.to_string()).await,
        };
        let mut line =
            Log::new(Level::Info, "harness.started").with("harness", spawn.harness.as_str());
        if life.busy() > 0 {
            // Its program was busy for a moment (written just before, ETXTBSY) and was tried
            // again: said once, on the line that says it started.
            line = line.with("busy_tries", life.busy());
        }
        self.log.write(&line);
        self.groups.started(life.id()).await;
        let (sink, stream) = localixd_transport::over(stdout, stdin, HARNESS_MESSAGE_BYTES);
        let (outbox, inbox) = localixd_acp::outbox();
        let deliver = ToCore {
            conn,
            mailbox: self.mailbox.clone(),
        };
        let (driven, log) = (outbox.clone(), self.log);
        self.tasks.spawn(async move {
            if let Err(error) =
                localixd_acp::drive_harness(Lines::new(sink, stream), deliver, driven, inbox).await
            {
                log.write(&Log::new(Level::Warn, "harness.connection_failed").with("error", error));
            }
        });
        let (stop, stopped) = oneshot::channel::<()>();
        let (mailbox, waited) = (self.mailbox.clone(), self.log);
        let (kept, group) = (self.groups.clone(), life.id());
        self.tasks.spawn(async move {
            // A dropped sender stops it too: the daemon is ending and nothing it started outlives it.
            let finished = life.run(async { drop(stopped.await) }).await;
            kept.ended(group).await;
            let ended = match finished {
                Ok(finished) => harness::ended_of(&finished),
                Err(error) => {
                    waited
                        .write(&Log::new(Level::Warn, "harness.wait_failed").with("error", error));
                    Ended {
                        code: None,
                        signal: None,
                        stopped: false,
                    }
                }
            };
            drop(
                mailbox
                    .send(Mail::Input(Input::Harness(
                        conn,
                        HarnessEvent::Ended(ended),
                    )))
                    .await,
            );
        });
        self.harnesses.insert(
            conn,
            Harness {
                outbox,
                stop: Some(stop),
            },
        );
    }

    /// Follows `access.toml` from now on: each change reaches the core as each device's grant.
    pub async fn follow_access(&self, follow: AccessFollow) {
        self.watch.follow_access(follow).await;
    }

    /// Follows the daemon's program from now on: replaced, the core is told to retire.
    pub async fn follow_binary(&self, follow: crate::watch::BinaryFollow) {
        self.watch.follow_binary(follow).await;
    }

    /// Carries out the core's git calls from now on with `git` (built once at start), and the
    /// files calls, whose search runs git from the same environment.
    pub fn serve_git(&mut self, git: GitShell) {
        self.files = Some(FilesLink::start(git.base()));
        self.git = Some(git);
    }

    /// Checks the harnesses against the machine again with `catalog` from now on, on a client's
    /// `_ai.localix/harnesses/refresh`.
    pub fn serve_harnesses(&mut self, catalog: std::sync::Arc<crate::catalog::Catalog>) {
        self.catalog = Some(catalog);
    }

    /// Serves the devices calls with `keeper` from now on (`localixd serve`).
    pub fn serve_devices(&mut self, keeper: crate::devices::DevicesKeeper) {
        self.devices.serve(keeper);
    }

    /// Keeps each harness's process group with `groups` from now on (`crate::groups`).
    pub fn keep_groups(&mut self, groups: crate::groups::Keeper) {
        self.groups = groups;
    }

    /// Once the shell has ended: closes every client once what was sent to it is out, and waits
    /// for each to be written, within a bound (the answers a client was sent reach it before the
    /// daemon exits, D3).
    pub async fn flush(&mut self) {
        client::flush(self.clients.values(), &mut self.connections).await;
    }
}

impl Executor for Adapters {
    type Connection = Accepted;

    async fn execute(&mut self, effect: Effect) {
        match effect {
            // A connection gone drops what is sent to it; its close comes back as mail.
            Effect::Client(conn, frame) => self.carry_client(conn, frame).await,
            // The core closes a connection only when its device is revoked: said first.
            Effect::CloseClient(conn) => {
                self.revocations.revoke(conn);
                if let Some(outbox) = self.clients.remove(&conn) {
                    let _gone = outbox.close().await;
                }
            }
            Effect::Spawn(spawn) => self.spawn(*spawn).await,
            Effect::Harness(conn, frame) => self.carry_harness(conn, frame).await,
            Effect::Stop(conn) => {
                if let Some(stop) = self
                    .harnesses
                    .get_mut(&conn)
                    .and_then(|harness| harness.stop.take())
                {
                    let _ended_already = stop.send(());
                }
            }
            Effect::Store(ask, call) => self.store.call(ask, call).await,
            Effect::Read(ask, call) => {
                self.tasks.spawn(crate::reads::read(
                    self.mailbox.clone(),
                    self.files.clone(),
                    self.catalog.clone(),
                    ask,
                    call,
                ));
            }
            Effect::Git(ask, call) => {
                self.tasks.spawn(crate::git::git(
                    self.mailbox.clone(),
                    ask,
                    self.git.clone(),
                    call,
                ));
            }
            Effect::Watch(call) => self.watch.call(call).await,
            Effect::Log(log) => self.log.write(&log),
            Effect::Exit => {}
            Effect::Devices(ask, call) => self.devices.call(&mut self.tasks, ask, call),
        }
    }

    fn open(&mut self, accepted: Accepted) -> Input {
        let conn = ConnId::new(self.next_conn);
        self.next_conn = self.next_conn.saturating_add(1);
        let (outbox, inbox) = localixd_acp::outbox();
        self.clients.insert(conn, outbox.clone());
        let listener = accepted.listener.then(|| accepted.grant.device.clone());
        self.revocations.opened(conn, accepted.revoke, listener);
        let deliver = ToCore {
            conn,
            mailbox: self.mailbox.clone(),
        };
        self.connections.spawn(client::serve(client::Serving {
            lines: accepted.lines,
            deliver,
            outbox,
            inbox,
            ends_daemon: accepted.ends_daemon,
            log: self.log,
        }));
        Input::Client(conn, ClientEvent::Opened(Box::new(accepted.grant)))
    }

    async fn arrived(&mut self, frame: Arrived) {
        self.take_frame(frame).await;
    }

    fn made(&mut self) -> Option<Input> {
        self.wires.made()
    }

    fn settled(&mut self) {
        self.revocations.settle(self.log);
    }

    fn heard(&mut self, input: &Input) {
        match input {
            Input::Client(conn, ClientEvent::Closed) => {
                self.clients.remove(conn);
                self.wires.client_gone(*conn);
                self.revocations.gone(*conn);
            }
            Input::Harness(conn, HarnessEvent::Ended(_)) => {
                self.harnesses.remove(conn);
                self.wires.harness_gone(*conn);
            }
            Input::Client(..)
            | Input::Harness(..)
            | Input::Store(..)
            | Input::Read(..)
            | Input::Git(..)
            | Input::Devices(..)
            | Input::Watch(_)
            | Input::Grants(_)
            | Input::Due
            | Input::Shutdown
            | Input::Retire
            | Input::Started { .. }
            | Input::Preparing(_) => {}
        }
    }
}

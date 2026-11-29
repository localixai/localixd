//! The keeper: the one task that owns the link machine, the invites and access's view of the
//! browser keys (P2: nothing else touches them, nothing locks). Each step hands the machine what
//! happened with the moment it happened and carries out what it says (`super::effects`); the one
//! timer is for the moment `Link::next_due` names (E5). The files say which link to keep: a change
//! replaces or closes it with no restart, and events of a link replaced are told to nobody.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use localixd_contracts::time::Now;
use localixd_core::{Level, Log};
use localixd_e2e::KeyPair;
use localixd_link::status::LinkStatus;
use localixd_link::{Control, DialId, Input, Link, Settings, StreamEvent, StreamKey};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinHandle};
use tokio::time::Instant;

use super::files::{self, Read, Wanted};
use super::stream::Order;
use super::wire::{Wire, Wss};
use super::{KeeperMail, LinkHandle, QUEUE};
use crate::adapters::Mailbox;
use crate::devices::AccessView;
use crate::invites::{InviteAsk, InviteDesk, Invites};
use crate::log::Logger;

/// What the keeper starts from, as `serve` read it.
pub struct Setup {
    /// The daemon's folder.
    pub home: PathBuf,
    /// The daemon's environment (`HOME` for `~` in `access.toml`, and the machine's report).
    pub env: BTreeMap<String, String>,
    /// The log.
    pub log: Logger,
    /// The shell's mailbox, where a served stream becomes a client connection.
    pub mailbox: Mailbox,
    /// What access says at the start.
    pub view: AccessView,
    /// The run's seed, for the backoff's jitter (V2).
    pub seed: u64,
}

/// The link as it runs now.
pub(super) struct Current {
    pub(super) generation: u64,
    pub(super) link: Link,
    pub(super) identity: Arc<KeyPair>,
    pub(super) token: Arc<str>,
    pub(super) controls: BTreeMap<DialId, AbortHandle>,
    pub(super) streams: BTreeMap<StreamKey, mpsc::Sender<Order>>,
}

pub(super) struct Keeper {
    pub(super) home: PathBuf,
    pub(super) env: BTreeMap<String, String>,
    pub(super) person: Arc<str>,
    pub(super) log: Logger,
    pub(super) mailbox: Mailbox,
    pub(super) own: mpsc::Sender<KeeperMail>,
    pub(super) started: Instant,
    pub(super) invites: Invites,
    pub(super) view: AccessView,
    pub(super) status: LinkStatus,
    pub(super) status_path: PathBuf,
    pub(super) applied: bool,
    pub(super) wanted: Option<Wanted>,
    pub(super) current: Option<Current>,
    pub(super) generation: u64,
    pub(super) seed: u64,
    pub(super) stopped: bool,
    /// Where dials go and the status file is written.
    pub(super) wire: Box<dyn Wire>,
}

/// Starts the keeper: an invite `localixd link` left is taken up first (a browser that pairs as
/// soon as the machine is online finds it), then the link the files name is dialled. A link named
/// with no credential, or a broken file, is an error at the start, said whole; after the start
/// the same only closes the link, and is logged.
///
/// # Errors
/// What is wrong with `daemon.toml` or `link.token`.
pub async fn start(setup: Setup) -> Result<(LinkHandle, InviteDesk, JoinHandle<()>), String> {
    let (link, desk, running) = start_on(setup, Box::new(Wss)).await?;
    Ok((link, desk, tokio::spawn(running)))
}

/// The keeper's own loop, for the caller to run: `serve` spawns it, the simulation runs it
/// under a bound on its steps.
pub(super) type Running = Pin<Box<dyn Future<Output = ()> + Send>>;

/// [`start`] on a wire of the caller's, its loop handed back unstarted.
///
/// # Errors
/// As [`start`].
pub(super) async fn start_on(
    setup: Setup,
    wire: Box<dyn Wire>,
) -> Result<(LinkHandle, InviteDesk, Running), String> {
    let at = files::wall().ok_or_else(|| "the clock is past the year 9999".to_owned())?;
    let (own, mail) = mpsc::channel(QUEUE);
    let (desk, asks) = mpsc::channel(QUEUE);
    let person: Arc<str> = setup.env.get("HOME").cloned().unwrap_or_default().into();
    let status_path = setup.home.join(files::LINK_STATUS);
    let invites = Invites::new(setup.home.clone());
    let mut keeper = Keeper {
        status: LinkStatus::new(std::process::id(), at),
        home: setup.home,
        env: setup.env,
        person,
        log: setup.log,
        mailbox: setup.mailbox,
        own: own.clone(),
        started: Instant::now(),
        invites,
        view: setup.view,
        status_path,
        applied: false,
        wanted: None,
        current: None,
        generation: 0,
        seed: setup.seed,
        stopped: false,
        wire,
    };
    keeper.take_invite().await;
    let home = keeper.home.clone();
    let read = blocking(move || files::read(&home)).await?;
    if read == Read::NoToken {
        return Err(files::missing_token(&keeper.home));
    }
    keeper.apply(read).await;
    let running = Box::pin(keeper.run(mail, asks));
    Ok((LinkHandle(own), desk, running))
}

/// Runs a small blocking file step on the blocking pool.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

impl Keeper {
    async fn run(
        mut self,
        mut mail: mpsc::Receiver<KeeperMail>,
        mut asks: mpsc::Receiver<InviteAsk>,
    ) {
        while !self.stopped {
            let due = self
                .current
                .as_ref()
                .and_then(|current| current.link.next_due());
            tokio::select! {
                got = mail.recv() => match got {
                    Some(got) => self.mail(got).await,
                    None => break,
                },
                Some(asked) = asks.recv() => {
                    let held = self.invites.add(asked.invite, &asked.by, files::unix_millis());
                    drop(asked.reply.send(held));
                }
                () = sleep_until(self.started, due) => self.step(Input::Due).await,
            }
        }
        self.stop_current().await;
    }

    /// The machine's clock: milliseconds since the keeper started.
    pub(super) fn now(&self) -> Now {
        Now::from_millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    async fn mail(&mut self, mail: KeeperMail) {
        match mail {
            KeeperMail::Files => self.reconcile().await,
            KeeperMail::InviteFile => self.take_invite().await,
            KeeperMail::View(view) => self.view = *view,
            KeeperMail::Control {
                generation,
                dial,
                event,
            } => {
                if let Some(current) = self.current_of(generation) {
                    if matches!(event, Control::Failed(_) | Control::Ended(_)) {
                        current.controls.remove(&dial);
                    }
                    self.step(Input::Control(dial, event)).await;
                }
            }
            KeeperMail::Stream {
                generation,
                key,
                event,
            } => {
                if let Some(current) = self.current_of(generation) {
                    if matches!(event, StreamEvent::Failed(_) | StreamEvent::Ended) {
                        current.streams.remove(&key);
                    }
                    self.step(Input::Stream(key, event)).await;
                }
            }
            KeeperMail::Ask(ask) => self.answer(ask),
            KeeperMail::Enrolled { result, reply } => self.enrolled(result, reply),
            KeeperMail::Stop => self.stopped = true,
        }
    }

    /// The link that runs, if `generation` is it: a replaced link's events are nobody's.
    fn current_of(&mut self, generation: u64) -> Option<&mut Current> {
        self.current
            .as_mut()
            .filter(|current| current.generation == generation)
    }

    /// One step of the machine, and what it says carried out.
    pub(super) async fn step(&mut self, input: Input) {
        let now = self.now();
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let mut out = Vec::with_capacity(4);
        current.link.on(now, input, &mut out);
        self.carry(out).await;
    }

    /// Reads the files again and makes the link what they say; a file half-edited by hand keeps
    /// the link that runs, and says so.
    async fn reconcile(&mut self) {
        let home = self.home.clone();
        let read = match blocking(move || files::read(&home)).await {
            Ok(read) => read,
            Err(error) => {
                let said = Log::new(Level::Warn, "link.unreadable").with("error", error);
                return self.log.write(&said);
            }
        };
        if read == Read::NoToken {
            let said = Log::new(Level::Warn, "link.unreadable")
                .with("error", files::missing_token(&self.home));
            self.log.write(&said);
        }
        let was = self.wanted.clone();
        self.apply(read).await;
        if was == self.wanted {
            return;
        }
        let link = self.wanted.as_ref().map_or_else(
            || "off".to_owned(),
            |wanted| files::host_of(&wanted.written).to_owned(),
        );
        self.log
            .write(&Log::new(Level::Info, "link.changed").with("link", link));
    }

    /// Makes the link the one `read` asks for: the same one is left running, another replaces it.
    async fn apply(&mut self, read: Read) {
        let wanted = match read {
            Read::Wanted(wanted) => Some(wanted),
            Read::Off | Read::NoToken => None,
        };
        if self.applied && self.wanted == wanted {
            return;
        }
        self.applied = true;
        self.stop_current().await;
        self.wanted.clone_from(&wanted);
        if let Some(at) = files::wall() {
            self.status
                .linked(wanted.as_ref().map(|wanted| wanted.written.as_str()), at);
            self.write_status().await;
        }
        let Some(wanted) = wanted else {
            return;
        };
        // A link is answered with the daemon's identity, made here if `localixd link` has not.
        let home = self.home.clone();
        let identity =
            match blocking(move || crate::identity::ensure(&home).map_err(|e| e.to_string())).await
            {
                Ok(identity) => Arc::new(identity),
                Err(error) => {
                    let said = Log::new(Level::Warn, "link.identity").with("error", error);
                    return self.log.write(&said);
                }
            };
        self.generation = self.generation.wrapping_add(1);
        let settings = Settings::new(wanted.url.clone(), self.seed ^ self.generation);
        let mut link = Link::new(settings);
        let mut out = Vec::with_capacity(2);
        link.start(self.now(), &mut out);
        self.current = Some(Current {
            generation: self.generation,
            link,
            identity,
            token: wanted.token.as_str().into(),
            controls: BTreeMap::new(),
            streams: BTreeMap::new(),
        });
        self.carry(out).await;
    }

    /// Stops the link that runs: no more dials, its socket dropped, its streams closed.
    async fn stop_current(&mut self) {
        self.step(Input::Stop).await;
        if let Some(current) = self.current.take() {
            for (_, control) in current.controls {
                control.abort();
            }
            for (_, orders) in current.streams {
                let _ended = orders.send(Order::Close).await;
            }
        }
    }

    /// Writes the status file as it is now, in order with every write before it.
    pub(super) async fn write_status(&mut self) {
        let (path, text) = (self.status_path.clone(), self.status.text());
        if let Err(error) = self.wire.status(path, text).await {
            let said = Log::new(Level::Warn, "link.status_unwritten").with("error", error);
            self.log.write(&said);
        }
    }
}

/// Waits for the due moment, or forever when nothing is due: no timer is armed then.
async fn sleep_until(started: Instant, due: Option<Now>) {
    match due {
        Some(due) => {
            let at = started + std::time::Duration::from_millis(due.as_millis());
            tokio::time::sleep_until(at).await;
        }
        None => std::future::pending().await,
    }
}

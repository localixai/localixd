//! The watches of the harnesses' sessions folders (the session index's outside changes): a task
//! of its own that composes the file system adapter's machine watches (`localixd-fs`, `FSEvents`
//! or inotify) with `localixd-files`'s `Watches`, which folds their events into the names changed
//! and keeps each watch up after a failure. Its waits are the due moments `Watches` names, one
//! timer for the earliest (E5); each settled burst reaches the shell as one
//! [`WatchEvent::Names`]. The same task follows the daemon's own folder ([`AccessFollow`]):
//! a settled change to `access.toml` or `devices.json` is read again and reaches the link's
//! keeper, then the shell as [`Input::Grants`] (a file that does not read keeps the grants as
//! they were, said in the log); one to the link's files reaches the keeper. And it follows the roots of
//! `_ai.localix/files/watch` (`crate::files::follow`): each root's changes, and the git folder
//! above a root inside a larger repository, reach the shell as [`WatchEvent::Files`]. And the
//! folders the harnesses are installed in: any settled change there reaches the shell as
//! [`WatchEvent::Install`]. And the daemon's own program ([`BinaryFollow`]): replaced, the shell
//! is told [`Input::Retire`] once. Every channel is bounded (S6).

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use localixd_contracts::ext::files::FilesChanged;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use localixd_core::{Input, WatchCall, WatchEvent};
use localixd_files::watch::{Effect, NamesKey, WatchId, Watches};
use localixd_fs::watch::{Hub, Watch, Watched};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::adapters::Mailbox;
use crate::files::follow::{Follows, Listener};
use crate::shell::Mail;

mod access;
mod binary;
#[cfg(test)]
mod tests;

pub use access::AccessFollow;
pub use binary::{BinaryFollow, program_file};

/// How many calls and reports wait before their sender waits.
const QUEUE: usize = 256;

/// What the watches' task is asked: the core's watches, `access.toml` or the program followed.
enum Order {
    Core(WatchCall),
    Access(AccessFollow),
    Binary(BinaryFollow),
}

/// Whose names a fold follows.
enum Follower {
    Harness(HarnessId),
    Access(AccessFollow),
    /// An install folder, by the path the core named it with.
    Install(String),
    /// A folder of the daemon's program (`Task::binary`).
    Binary,
}

/// The watches' end the executor sends to.
#[derive(Debug)]
pub struct WatchLink(mpsc::Sender<Order>);

impl WatchLink {
    /// Starts the watches' task, its outcomes sent to `mailbox`. Inside the runtime.
    #[must_use]
    pub fn start(mailbox: Mailbox) -> Self {
        let (send, calls) = mpsc::channel(QUEUE);
        tokio::spawn(run(calls, mailbox));
        Self(send)
    }

    /// Hands the watches one call; a task gone takes nothing, and the shell is ending then.
    pub async fn call(&self, call: WatchCall) {
        drop(self.0.send(Order::Core(call)).await);
    }

    /// Follows `access.toml` from now on.
    pub async fn follow_access(&self, follow: AccessFollow) {
        drop(self.0.send(Order::Access(follow)).await);
    }

    /// Follows the daemon's program from now on (`serve`).
    pub async fn follow_binary(&self, follow: BinaryFollow) {
        drop(self.0.send(Order::Binary(follow)).await);
    }
}

/// The task's state: the folds, the machine watches open, and whose names each fold follows.
struct Task {
    started: Instant,
    watches: Watches<Listener>,
    /// The one machine watcher every folder is watched by.
    hub: Hub,
    open: BTreeMap<WatchId, Watch>,
    followers: BTreeMap<NamesKey, Follower>,
    reports: mpsc::Sender<Watched<WatchId>>,
    mailbox: Mailbox,
    /// The roots of `_ai.localix/files/watch` followed.
    follows: Follows,
    /// Where a root's git folder, looked for off the task, is said: the root, its turn, the
    /// folder.
    found: mpsc::Sender<(String, u64, Option<String>)>,
    /// The install folders followed, each by its fold.
    installs: BTreeMap<String, NamesKey>,
    /// The daemon's program, until it is found replaced.
    binary: Option<BinaryFollow>,
}

async fn run(mut calls: mpsc::Receiver<Order>, mailbox: Mailbox) {
    let (reports, mut seen) = mpsc::channel(QUEUE);
    let (found, mut git_dirs) = mpsc::channel(QUEUE);
    let mut task = Task {
        started: Instant::now(),
        watches: Watches::default(),
        hub: Hub::start(),
        open: BTreeMap::new(),
        followers: BTreeMap::new(),
        reports,
        mailbox,
        follows: Follows::default(),
        found,
        installs: BTreeMap::new(),
        binary: None,
    };
    let mut out = Vec::with_capacity(8);
    loop {
        let due = task.watches.next_due();
        tokio::select! {
            call = calls.recv() => match call {
                Some(Order::Core(WatchCall::Follow { harness, root })) => {
                    let key = task.watches.watch_names(&real(root).await, &mut out);
                    task.followers.insert(key, Follower::Harness(harness));
                }
                Some(Order::Core(WatchCall::FollowFiles { root })) => task.follow_files(root, &mut out),
                Some(Order::Core(WatchCall::UnfollowFiles { root })) => {
                    task.follows.unfollow(&root, &mut task.watches, &mut out);
                }
                Some(Order::Core(WatchCall::FollowInstall { place })) => {
                    task.follow_install(place, &mut out).await;
                }
                Some(Order::Core(WatchCall::UnfollowInstall { place })) => {
                    if let Some(key) = task.installs.remove(&place) {
                        task.followers.remove(&key);
                        task.watches.unwatch_names(key, &mut out);
                    }
                }
                Some(Order::Access(follow)) => {
                    let home = real(follow.home.to_string_lossy().into_owned()).await;
                    let key = task.watches.watch_names(&home, &mut out);
                    task.followers.insert(key, Follower::Access(follow));
                }
                Some(Order::Binary(follow)) => {
                    for folder in follow.folders() {
                        let key = task.watches.watch_names(&real(folder).await, &mut out);
                        task.followers.insert(key, Follower::Binary);
                    }
                    task.binary = Some(follow);
                }
                None => break,
            },
            Some((root, turn, git)) = git_dirs.recv() => {
                task.follows.found(&root, turn, git, &mut task.watches, &mut out);
            }
            Some(report) = seen.recv() => {
                let now = task.now();
                match report {
                    Watched::Seen { tag, path } => task.watches.seen(now, tag, path.as_deref()),
                    Watched::Failed { tag } => {
                        if let Some(watch) = task.open.remove(&tag) {
                            watch.close();
                        }
                        task.watches.failed(now, tag, &mut out);
                    }
                }
            }
            () = sleep_until(task.started, due) => {
                let now = task.now();
                task.watches.on_due(now, &mut out);
            }
        }
        if !task.carry(&mut out).await {
            break;
        }
    }
    for (_, watch) in std::mem::take(&mut task.open) {
        watch.close();
    }
}

impl Task {
    fn now(&self) -> Now {
        Now::from_millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    /// Follows a root of `_ai.localix/files/watch`, and looks for its repository's git folder
    /// above it off the task (bounded reads); what is found comes back through `found`.
    fn follow_files(&mut self, root: String, out: &mut Vec<Effect<Listener>>) {
        let Some(turn) = self.follows.follow(&root, &mut self.watches, out) else {
            return;
        };
        let found = self.found.clone();
        tokio::spawn(async move {
            let git = crate::files::follow::git_dir_to_watch(root.clone()).await;
            drop(found.send((root, turn, git)).await);
        });
    }

    /// Follows an install folder, once however often it is asked.
    async fn follow_install(&mut self, place: String, out: &mut Vec<Effect<Listener>>) {
        if self.installs.contains_key(&place) {
            return;
        }
        let key = self.watches.watch_names(&real(place.clone()).await, out);
        self.followers.insert(key, Follower::Install(place.clone()));
        self.installs.insert(place, key);
    }

    /// Tells the shell each change of a followed root; false once the shell is gone.
    async fn tell(&self, changes: Vec<FilesChanged>) -> bool {
        for change in changes {
            let input = Input::Watch(WatchEvent::Files(change));
            if self.mailbox.send(Mail::Input(input)).await.is_err() {
                return false;
            }
        }
        true
    }

    /// Carries out what the watches asked, and what that asks in turn; false once the shell is
    /// gone.
    async fn carry(&mut self, out: &mut Vec<Effect<Listener>>) -> bool {
        let mut queue: VecDeque<Effect<Listener>> = out.drain(..).collect();
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Open { id, root } => {
                    let (hub, reports) = (self.hub.clone(), self.reports.clone());
                    let opened =
                        tokio::task::spawn_blocking(move || hub.open(&root, id, reports)).await;
                    let mut more = Vec::new();
                    match opened {
                        Ok(Ok(watch)) => {
                            self.open.insert(id, watch);
                            self.watches.opened(id, &mut more);
                        }
                        // Refused or never ran: opened again later, at the moment `Watches` says.
                        Ok(Err(_)) | Err(_) => self.watches.failed(self.now(), id, &mut more),
                    }
                    queue.extend(more);
                }
                Effect::Close { id } => {
                    if let Some(watch) = self.open.remove(&id) {
                        watch.close();
                    }
                }
                Effect::Names { key, names } => {
                    let input = match self.followers.get(&key) {
                        Some(Follower::Harness(harness)) => {
                            let harness = harness.clone();
                            Input::Watch(WatchEvent::Names { harness, names })
                        }
                        Some(Follower::Access(follow)) => {
                            let Some(grants) = follow.changed(names.as_deref()).await else {
                                continue;
                            };
                            Input::Grants(grants)
                        }
                        Some(Follower::Install(place)) => Input::Watch(WatchEvent::Install {
                            place: place.clone(),
                        }),
                        Some(Follower::Binary) => {
                            let replaced = match &self.binary {
                                Some(follow) => follow.replaced().await,
                                None => false,
                            };
                            if !replaced {
                                continue;
                            }
                            self.binary = None;
                            Input::Retire
                        }
                        None => continue,
                    };
                    if self.mailbox.send(Mail::Input(input)).await.is_err() {
                        return false;
                    }
                }
                Effect::Changed(change) => {
                    if !self.tell(Follows::changed(&self.watches, &change)).await {
                        return false;
                    }
                }
                Effect::Dropped { listeners, .. } => {
                    let mut more = Vec::new();
                    let told = self
                        .follows
                        .dropped(listeners, &mut self.watches, &mut more);
                    queue.extend(more);
                    if !self.tell(told).await {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// The folder as the system names it (`FSEvents` reports `/private/var` for `/var`); as given
/// when it does not exist yet, and the watch is opened again until it does.
async fn real(root: String) -> String {
    let given = PathBuf::from(&root);
    tokio::task::spawn_blocking(move || std::fs::canonicalize(given).ok())
        .await
        .ok()
        .flatten()
        .map_or(root, |real| real.to_string_lossy().into_owned())
}

/// Waits for the watches' due moment, or forever when nothing is due.
async fn sleep_until(started: Instant, due: Option<Now>) {
    match due {
        Some(due) => {
            let at = started + std::time::Duration::from_millis(due.as_millis());
            tokio::time::sleep_until(at).await;
        }
        None => std::future::pending().await,
    }
}

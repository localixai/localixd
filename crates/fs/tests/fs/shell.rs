//! The shell's part, as far as watches go: `localixd-files`'s `Watches` driven by real machine
//! watches, on real time. One bounded mailbox, one timer armed for the one next due moment, and
//! the reads composed of an open file and `TailRead`.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use localixd_contracts::ext::files::FilesChanged;
use localixd_contracts::time::Now;
use localixd_files::read::anchor_span;
use localixd_files::tail::{Tail, TailRead};
use localixd_files::watch::{Effect, NamesKey, WatchId, Watches};
use localixd_fs::session::{Identity, Opened};
use localixd_fs::watch::{Hub, Watch, Watched};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub(crate) struct Shell {
    pub(crate) watches: Watches<u32>,
    pub(crate) changes: Vec<FilesChanged>,
    pub(crate) names: Vec<Option<Vec<String>>>,
    mailbox: mpsc::Receiver<Watched<WatchId>>,
    sender: mpsc::Sender<Watched<WatchId>>,
    hub: Hub,
    open: BTreeMap<WatchId, Watch>,
    effects: Vec<Effect<u32>>,
    start: Instant,
}

impl Shell {
    pub(crate) fn new() -> Self {
        let (sender, mailbox) = mpsc::channel(1024);
        Self {
            watches: Watches::default(),
            changes: Vec::new(),
            names: Vec::new(),
            mailbox,
            sender,
            hub: Hub::start(),
            open: BTreeMap::new(),
            effects: Vec::new(),
            start: Instant::now(),
        }
    }

    fn now(&self) -> Now {
        let millis = u64::try_from(self.start.elapsed().as_millis()).unwrap();
        Now::from_millis(millis)
    }

    async fn apply(&mut self) {
        while !self.effects.is_empty() {
            for effect in std::mem::take(&mut self.effects) {
                self.carry(effect).await;
            }
        }
    }

    async fn carry(&mut self, effect: Effect<u32>) {
        match effect {
            Effect::Open { id, root } => {
                let (hub, sender) = (self.hub.clone(), self.sender.clone());
                let opening =
                    tokio::task::spawn_blocking(move || hub.open(&root, id, sender)).await;
                match opening.unwrap() {
                    Ok(watch) => {
                        self.open.insert(id, watch);
                        self.watches.opened(id, &mut self.effects);
                    }
                    Err(_) => self.watches.failed(self.now(), id, &mut self.effects),
                }
            }
            Effect::Close { id } => {
                if let Some(watch) = self.open.remove(&id) {
                    watch.close();
                }
            }
            Effect::Changed(change) => self.changes.push(change),
            Effect::Dropped { .. } => {}
            Effect::Names { names, .. } => self.names.push(names),
        }
    }

    pub(crate) async fn watch(&mut self, root: &Path) {
        self.watches
            .watch(root.to_str().unwrap(), 1, &mut self.effects);
        self.apply().await;
    }

    pub(crate) async fn watch_names(&mut self, root: &Path) -> NamesKey {
        let key = self
            .watches
            .watch_names(root.to_str().unwrap(), &mut self.effects);
        self.apply().await;
        key
    }

    /// Takes reports and meets due moments until `done` holds or `within` passes; whether it
    /// holds.
    pub(crate) async fn until(&mut self, within: Duration, done: impl Fn(&Self) -> bool) -> bool {
        let end = Instant::now() + within;
        while !done(self) {
            let due = self
                .watches
                .next_due()
                .map(|due| self.start + Duration::from_millis(due.as_millis()));
            let wake = due.map_or(end, |due| due.min(end));
            tokio::select! {
                Some(report) = self.mailbox.recv() => match report {
                    Watched::Seen { tag, path } => {
                        self.watches.seen(self.now(), tag, path.as_deref());
                    }
                    Watched::Failed { tag } => {
                        self.watches.failed(self.now(), tag, &mut self.effects);
                        self.apply().await;
                    }
                },
                () = tokio::time::sleep_until(wake) => {
                    if Instant::now() >= end {
                        return done(self);
                    }
                    self.watches.on_due(self.now(), &mut self.effects);
                    self.apply().await;
                }
            }
        }
        true
    }

    /// Whether a change named `dir` among its folders.
    pub(crate) fn said_dir(&self, dir: &str) -> bool {
        self.changes.iter().any(|change| {
            change
                .dirs
                .as_ref()
                .is_some_and(|dirs| dirs.iter().any(|d| d == dir))
        })
    }

    /// Whether a names flush named `name`.
    pub(crate) fn said_name(&self, name: &str) -> bool {
        self.names.iter().any(|names| {
            names
                .as_ref()
                .is_some_and(|names| names.iter().any(|n| n == name))
        })
    }
}

/// One read of a session file from `from`, at most `max` bytes of lines: the lines, and the
/// file they came from; `None` when there is no file.
pub(crate) fn tail(path: &Path, from: u64, max: u64) -> Option<(Tail, Identity)> {
    let opened = Opened::open(path).unwrap()?;
    let identity = opened.identity();
    let mut read = TailRead::new(from, max, identity.size);
    let mut buffer = Vec::new();
    while let Some(span) = read.next_read() {
        buffer.resize(span.len, 0);
        let got = opened.read_at(span.offset, &mut buffer).unwrap();
        read.feed(&buffer[..got]);
    }
    Some((read.finish(), identity))
}

/// The anchor at `at`: a hash of the bytes before it; `None` when the file is gone or now
/// ends before `at`.
pub(crate) fn anchor(path: &Path, at: u64) -> Option<String> {
    let opened = Opened::open(path).unwrap()?;
    let span = anchor_span(at);
    opened.hash_span(span.start, span.end()).unwrap()
}

//! What is seen of each live session's file: the agent's own files are the truth of a session's
//! history, and what the stream keeps of it (its book) is derived from the harness and dropped the
//! moment the files say it may be wrong.
//!
//! The index follows the folder of every harness that names one (`index/outside.rs`); the same
//! names reach here (`watched`). A change to a session's file while the daemon's own work runs in
//! it ([`OWN_WRITES_MS`]) is noted: its print read and kept. Any other change, or a change the
//! watch cannot name for a file not known unchanged, is a session continued outside: its book is
//! forgotten and, when idle, it is closed in its harness, which would otherwise go on from what it
//! had in memory, so its next opening replays from the file. At use, before an idle session's
//! book is served (`unchanged`), its file is printed again and compared with what was kept.
//! Nothing here is a timer (E5): "a moment ago" is a comparison of two moments.

use std::path::Path;
use std::time::Duration;

use localixd_contracts::acp::Error;
use localixd_contracts::ids::SessionId;
use localixd_contracts::time::Now;
use serde_json::json;

use super::book::Bounds;
use super::live::{Live, Work};
use super::{Sessions, Wait, Waiting};
use crate::effect::{Level, Log};
use crate::harnesses::HarnessEntry;
use crate::io::{Print, ReadCall, WatchEvent};
use crate::{World, machine};

/// How long after the daemon or its harness last did something in a session a change to its file is
/// taken as their own: the watch says a write within a second (the session files' longest wait),
/// with room to spare.
pub const OWN_WRITES_MS: u64 = 3_000;

/// A live session's file as the daemon last knew it: the path a change named, and its print
/// after a change of the daemon's own (none: nothing known to compare).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    path: String,
    print: Option<Print>,
}

/// Whether a changed name is the session's file: the name's last part holds the harness's
/// session id.
fn is_file_of(name: &str, harness_session: &str) -> bool {
    name.rsplit('/')
        .next()
        .is_some_and(|last| last.contains(harness_session))
}

/// Something of the daemon's own runs in the session, or ran a moment ago: a change to its file
/// now is the daemon's own.
fn own_now(live: &Live, now: Now) -> bool {
    live.busy()
        || !live.asks.is_empty()
        || live
            .spoke_at
            .is_some_and(|at| now <= at.after(Duration::from_millis(OWN_WRITES_MS)))
}

impl Sessions {
    /// Follows the files of every harness that can run here and names its sessions folder: the
    /// folders the index watches from a client's first connection on. Their idle sessions are
    /// held when left and served from the book while their files say nothing changed.
    #[must_use]
    pub fn following(mut self, harnesses: &[HarnessEntry]) -> Self {
        self.follow(harnesses);
        self
    }

    /// Follows the files of every harness in `harnesses` that can run here and names its
    /// sessions folder: at boot, and after each check of the harnesses (one found since).
    pub(super) fn follow(&mut self, harnesses: &[HarnessEntry]) {
        self.follows = harnesses
            .iter()
            .filter(|entry| entry.launch.is_some() && entry.sessions_dir.is_some())
            .map(|entry| entry.summary.id.clone())
            .collect();
    }

    /// Names changed under a followed harness's folder: each live session they name, judged; `None`
    /// judges every one.
    pub(crate) fn watched(&mut self, world: &mut World, event: &WatchEvent) {
        let WatchEvent::Names { harness, names } = event else {
            return;
        };
        let root = world
            .pool()
            .entry(harness)
            .and_then(|entry| entry.sessions_dir.clone());
        let Some(root) = root.filter(|_| self.follows.contains(harness)) else {
            return;
        };
        let live = &self.live;
        self.seen.retain(|id, _| live.get(id).is_some());
        for id in self.live.in_harness(harness) {
            let Some(own) = self.live.get(&id).map(|live| live.harness_session.clone()) else {
                continue;
            };
            if let Some(names) = names {
                let Some(name) = names.iter().find(|name| name.contains(own.as_str())) else {
                    continue;
                };
                if is_file_of(name, &own) {
                    let path = Path::new(&root).join(name).to_string_lossy().into_owned();
                    if self.seen.get(&id).is_none_or(|seen| seen.path != path) {
                        self.seen.insert(id.clone(), Seen { path, print: None });
                    }
                }
            }
            self.judge(world, &id, names.is_none());
        }
    }

    /// A change to the session's file: its own is noted; any other drops what is kept of it.
    fn judge(&mut self, world: &mut World, id: &SessionId, unknown: bool) {
        let own = self
            .live
            .get(id)
            .is_some_and(|live| own_now(live, world.now()));
        let seen = self.seen.get(id);
        let path = seen.map(|seen| seen.path.clone());
        let known = seen.is_some_and(|seen| seen.print.is_some());
        match path {
            Some(path) if own => {
                let wait = Wait::Noted {
                    id: id.clone(),
                    path: path.clone(),
                };
                Self::print(world, path, wait);
            }
            None if own => {}
            // What changed is not known: a file known as it was is kept once it prints the same.
            Some(path) if unknown && known => {
                let wait = Wait::Judged {
                    id: id.clone(),
                    path: path.clone(),
                };
                Self::print(world, path, wait);
            }
            Some(_) | None => self.changed_outside(world, id),
        }
    }

    /// Asks the file at `path` printed; the answer goes on as `wait` says.
    fn print(world: &mut World, path: String, wait: Wait) {
        world.read(
            ReadCall::Print(path),
            machine::Waiting::Sessions(Waiting(wait)),
        );
    }

    /// The print of the file after a change of the daemon's own: kept, to compare at use.
    pub(super) fn noted(&mut self, id: &SessionId, path: &str, print: Option<Print>) {
        if let Some(seen) = self.seen.get_mut(id).filter(|seen| seen.path == path) {
            seen.print = print;
        }
    }

    /// The print after a change the watch could not name: the same keeps the book.
    pub(super) fn judged(
        &mut self,
        world: &mut World,
        id: &SessionId,
        path: &str,
        print: Option<Print>,
    ) {
        if !self.same(id, path, print) {
            self.changed_outside(world, id);
        }
    }

    /// Whether `print` is the one kept of the session's file at `path`.
    fn same(&self, id: &SessionId, path: &str, print: Option<Print>) -> bool {
        self.seen
            .get(id)
            .is_some_and(|seen| seen.path == path && seen.print.is_some() && seen.print == print)
    }

    /// At use, before an idle session's book is served: `work` back when it may be served now
    /// (nothing known to compare, or the daemon's own change not yet said by the watch); else it
    /// is held, the session's opening with it, until its file is printed again (`checked`).
    pub(super) fn unchanged(
        &mut self,
        world: &mut World,
        id: &SessionId,
        work: Work,
        tail: Option<Bounds>,
    ) -> Option<Work> {
        let now = world.now();
        let path = match (self.live.get_mut(id), self.seen.get(id)) {
            (Some(live), Some(seen)) if !own_now(live, now) && seen.print.is_some() => {
                live.opening = true;
                seen.path.clone()
            }
            _ => return Some(work),
        };
        let wait = Wait::Checked {
            id: id.clone(),
            work: Box::new(work),
            tail,
            path: path.clone(),
        };
        Self::print(world, path, wait);
        None
    }

    /// The file printed again at use: the same serves the book with nothing asked of the
    /// harness; another drops it, closes the session there and replays it.
    pub(super) fn checked(&mut self, world: &mut World, wait: Wait, print: Option<Print>) {
        let Wait::Checked {
            id,
            work,
            tail,
            path,
        } = wait
        else {
            return;
        };
        if !self.same(&id, &path, print) {
            self.forget_kept(world, &id);
            self.close_idle(world, &id);
        }
        let Some(live) = self.live.get_mut(&id) else {
            let from = work.from();
            let error = Error::session_not_found(id.as_str().to_owned());
            return world.answer(from.conn, from.req, Err(error));
        };
        live.opening = false;
        let open = live.open;
        let whole = self
            .streams
            .get(&id)
            .is_some_and(super::stream::Stream::whole);
        if open && whole {
            let from = work.from();
            self.join_book(world, &id, from.conn, tail);
            self.answer_state(world, &id, from);
        } else {
            self.reopen(world, &id, *work, true);
        }
        self.pump(world, &id);
    }

    /// The session was continued outside: its book goes, and, when nothing of the daemon's own runs
    /// in it and no opening is under way, it is closed in its harness.
    fn changed_outside(&mut self, world: &mut World, id: &SessionId) {
        self.forget_kept(world, id);
        let Some(live) = self.live.get(id) else {
            return;
        };
        if live.opening {
            return;
        }
        if live.unneeded() {
            return self.close_there(world, id, None);
        }
        self.close_idle(world, id);
    }

    fn forget_kept(&mut self, world: &mut World, id: &SessionId) {
        self.streams
            .counted(id, super::stream::Stream::forget_history);
        if let Some(seen) = self.seen.get_mut(id) {
            seen.print = None;
        }
        let harness = self
            .live
            .get(id)
            .map(|live| live.harness.as_str().to_owned());
        world.log(
            Log::new(Level::Info, "session.changed_outside")
                .with("harness", harness.unwrap_or_default()),
        );
    }

    /// Closes an open, idle session in its harness and keeps serving it: its next opening
    /// resumes it there from its file.
    fn close_idle(&mut self, world: &mut World, id: &SessionId) {
        let Some(live) = self.live.get_mut(id) else {
            return;
        };
        if !live.open || live.busy() || !live.asks.is_empty() {
            return;
        }
        live.open = false;
        let params = json!({ "sessionId": live.harness_session });
        let harness = live.harness.clone();
        let waiting = machine::Waiting::Sessions(Waiting(Wait::Closed { from: None }));
        // A harness not running holds nothing open: there is nothing to close.
        let _not_running = world.ask_harness(&harness, "session/close", params, waiting);
    }
}

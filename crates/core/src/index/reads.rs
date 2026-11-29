//! Harnesses' lists read into the index, one read at a time per harness: what is asked while a read
//! runs is merged into the next (`due`), so a burst of outside writes is as many reads as it takes,
//! never one per write and never a timer. A read asks the harness `session/list` page by page,
//! newest first, until what it wants is found; the sessions it meets for the first time get the
//! daemon's ids from the store, a page at once. A read that fails is asked again by the next
//! event or list (`failed.rs` says what a client is told of a first read that fails).

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ext::sessions::SessionsReadFailure;
use localixd_contracts::ids::HarnessId;
use localixd_contracts::store::SessionRecord;
use serde::Deserialize;
use serde_json::{Value, json};

use super::failed::Failure;
use super::visit::{Info, Visit, found};
use super::{Index, Waiting};
use crate::effect::{Level, Log, SessionKey, StoreCall};
use crate::{World, machine};

/// Past this many names waiting, the whole list is read instead.
const NAMES_KEPT: usize = 256;

/// What a read of one harness's list is for: its whole list (the first read, or a watch that
/// does not know what changed), its newest pages until one holds nothing new, or the names of
/// the files an outside write changed, read until each is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Want {
    All,
    Newest,
    Names(BTreeSet<String>),
}

fn merged(due: Option<Want>, want: Want) -> Want {
    match (due, want) {
        (None, want) => want,
        (Some(Want::Names(mut due)), Want::Names(more)) => {
            due.extend(more);
            if due.len() > NAMES_KEPT {
                Want::All
            } else {
                Want::Names(due)
            }
        }
        (Some(Want::Newest), Want::Newest) => Want::Newest,
        (Some(_), _) => Want::All,
    }
}

/// A harness's page.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    sessions: Vec<Info>,
    #[serde(default)]
    next_cursor: Option<String>,
}

/// A read under way.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub(crate) want: Want,
    /// The names still to find (a read for names).
    pub(crate) names: Option<BTreeSet<String>>,
    pub(crate) seen: BTreeSet<String>,
    /// The list's `seq` when it began.
    pub(crate) start: u64,
    /// Whether this page told anything.
    pub(crate) moved: bool,
    pub(crate) page: Vec<Info>,
    pub(crate) next: Option<String>,
}

/// One harness's reads.
#[derive(Debug, Clone, Default)]
pub(crate) struct Reading {
    /// Whether the whole list was read once: until then the harness is `pending`.
    pub(crate) built: bool,
    read: Option<Read>,
    /// What must be read once the read under way ends.
    due: Option<Want>,
    /// Sessions the daemon deleted while a read was under way, which it must not bring back.
    pub(crate) tombstones: BTreeSet<String>,
    /// Why the last first read failed, until a read starts again: the harness is not pending
    /// meanwhile, and listeners are told this.
    pub(crate) failure: Option<SessionsReadFailure>,
}

impl Index {
    /// Whether the harness's whole list was read once.
    pub(crate) fn built(&self, harness: &HarnessId) -> bool {
        self.reads.get(harness).is_some_and(|reading| reading.built)
    }

    /// Asks for a read; it runs now when `now`, else when [`Index::flush`] next runs.
    pub(crate) fn want(&mut self, world: &mut World, harness: &HarnessId, want: Want, now: bool) {
        let reading = self.reads.entry(harness.clone()).or_default();
        reading.due = Some(merged(reading.due.take(), want));
        if now {
            self.pump(world, harness);
        }
    }

    /// Runs every read asked for and not yet run, of the harnesses already read once.
    pub(crate) fn flush(&mut self, world: &mut World) {
        let due: Vec<HarnessId> = self
            .reads
            .iter()
            .filter(|(_, reading)| reading.built && reading.due.is_some())
            .map(|(harness, _)| harness.clone())
            .collect();
        for harness in due {
            self.pump(world, &harness);
        }
    }

    /// The harness's whole list is read once, now, unless it was or is being read.
    pub(crate) fn need(&mut self, world: &mut World, harness: &HarnessId) {
        if !self.built(harness) {
            self.follow(world, harness);
            self.want(world, harness, Want::All, true);
        }
    }

    /// Starts the next read asked for, unless one runs or the harness cannot run: then what is
    /// asked waits for the next event or list.
    fn pump(&mut self, world: &mut World, harness: &HarnessId) {
        let start = self.changes(world).seq();
        let runs = self.runs(world, harness);
        let Some(reading) = self.reads.get_mut(harness) else {
            return;
        };
        if reading.read.is_some() || (!runs && reading.due.is_some()) {
            return;
        }
        let Some(want) = reading.due.take() else {
            reading.tombstones.clear();
            return;
        };
        let names = match &want {
            Want::Names(names) => Some(names.clone()),
            Want::All | Want::Newest => None,
        };
        reading.failure = None;
        reading.read = Some(Read {
            want,
            names,
            seen: BTreeSet::new(),
            start,
            moved: false,
            page: Vec::new(),
            next: None,
        });
        self.ask_page(world, harness, None);
    }

    fn ask_page(&mut self, world: &mut World, harness: &HarnessId, cursor: Option<String>) {
        let params = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        let waiting = machine::Waiting::Index(Waiting::Page(harness.clone()));
        if let Err(error) = world.ask_harness(harness, "session/list", params, waiting) {
            self.failed(world, harness, Failure::of_error(harness, &error));
        }
    }

    /// The read ended in failure: asked again by the next event or list, never on a clock. A
    /// first read that fails ends the wait for it: the harness is pending no more, and each
    /// listener is told why. One the daemon's own end cut is logged at debug: nothing failed.
    pub(crate) fn failed(&mut self, world: &mut World, harness: &HarnessId, failure: Failure) {
        let level = if world.pool().ending() {
            Level::Debug
        } else {
            Level::Warn
        };
        world.log(
            Log::new(level, "sessions.read")
                .with("harness", harness.as_str())
                .with("error", i64::from(failure.told.code))
                .with("why", failure.why),
        );
        let built = self.built(harness);
        let Some(reading) = self.reads.get_mut(harness) else {
            return;
        };
        let Some(read) = reading.read.take() else {
            return;
        };
        reading.due = Some(merged(reading.due.take(), read.want));
        reading.tombstones.clear();
        if !built {
            reading.failure = Some(failure.told);
            self.tell_pending(world, harness);
        }
    }

    /// A page came: the sessions the index has not met go to the store first.
    pub(crate) fn paged(&mut self, world: &mut World, harness: &HarnessId, answer: Value) {
        let page = match serde_json::from_value::<Page>(answer) {
            Ok(page) => page,
            Err(error) => {
                let message = format!("{harness} answered session/list with no session list");
                let failure = Failure::internal(harness, &message, error.to_string());
                return self.failed(world, harness, failure);
            }
        };
        let Some(read) = self.reads.get_mut(harness).and_then(|r| r.read.as_mut()) else {
            return;
        };
        read.page = page.sessions;
        read.next = page.next_cursor;
        let keys: Vec<SessionKey> = read
            .page
            .iter()
            .filter(|info| self.rows.find(harness, &info.session_id).is_none())
            .map(|info| SessionKey {
                harness: harness.clone(),
                harness_session: info.session_id.clone(),
                cwd: info.cwd.clone(),
            })
            .collect();
        if keys.is_empty() {
            return self.visit_page(world, harness, Vec::new());
        }
        let waiting = machine::Waiting::Index(Waiting::Records(harness.clone()));
        world.store(StoreCall::Records(keys), waiting);
    }

    /// The store's records of a page's new sessions, then the page is visited in order.
    pub(crate) fn visit_page(
        &mut self,
        world: &mut World,
        harness: &HarnessId,
        records: Vec<SessionRecord>,
    ) {
        let mut records: BTreeMap<String, SessionRecord> = records
            .into_iter()
            .map(|record| (record.harness_session.clone(), record))
            .collect();
        let Some(mut read) = self.reads.get_mut(harness).and_then(|r| r.read.take()) else {
            return;
        };
        let built = self.built(harness);
        read.moved = false;
        for info in std::mem::take(&mut read.page) {
            read.seen.insert(info.session_id.clone());
            let named = read
                .names
                .as_mut()
                .is_some_and(|names| found(names, &info.session_id));
            let record = records.remove(&info.session_id);
            let how = Visit {
                named,
                names: read.names.is_some(),
                built,
            };
            read.moved |= self.visit(world, harness, info, record, how);
        }
        let done = read.names.as_ref().is_some_and(BTreeSet::is_empty)
            || (read.want == Want::Newest && !read.moved);
        match read.next.take() {
            Some(next) if !done => {
                if let Some(reading) = self.reads.get_mut(harness) {
                    reading.read = Some(read);
                }
                self.ask_page(world, harness, Some(next));
            }
            next => {
                if next.is_none() {
                    self.unlisted(world, harness, &read);
                }
                self.ended(world, harness, &read.want);
            }
        }
    }

    /// A read ended: the first whole one makes the harness no longer pending; then the next.
    fn ended(&mut self, world: &mut World, harness: &HarnessId, want: &Want) {
        let first = *want == Want::All && !self.built(harness);
        if let Some(reading) = self.reads.get_mut(harness) {
            reading.built |= *want == Want::All;
        }
        if first {
            self.tell_pending(world, harness);
        }
        self.pump(world, harness);
    }

    /// The daemon deleted the session: a read under way must not bring it back.
    pub(crate) fn tombstone(&mut self, harness: &HarnessId, harness_session: &str) {
        if let Some(reading) = self.reads.get_mut(harness)
            && reading.read.is_some()
        {
            reading.tombstones.insert(harness_session.to_owned());
        }
    }
}

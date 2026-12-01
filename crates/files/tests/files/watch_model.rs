//! V1 for the watch folding: any sequence of events, floods, failures, refusals and time passing
//! makes [`Watches`] say what a model of a root's watch and a harness folder's names watch (each
//! kept up after a failure) says, at the same millisecond. The model is written with timers, a
//! list fired in order of due time and then of arming (`timers`); the machine has no timer at
//! all, only due moments, and [`Drive::pass`] checks that every one lies ahead and that meeting
//! it leaves nothing due behind (no wake-up spent on nothing).

use std::collections::BTreeSet;

use localixd_files::watch::{MOST_DIRS, MOST_EVENTS, MOST_NAMES, MOST_REARM_MS, REARM_MS};
use proptest::prelude::*;

use super::drive::Drive;

mod timers;
use timers::{Timer, Timers};

/// What a model says: a change of a root as `(dirs, git)`, or a names flush.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    Root(Option<Vec<String>>, bool),
    Names(Option<Vec<String>>),
}

/// A root's watch or a harness folder's names watch, kept up after a failure, written with
/// timers.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the model's state, one field for each flag the watches keep"
)]
struct Model {
    names_mode: bool,
    timers: Timers,
    now: u64,
    up: bool,
    backoff: u64,
    said: Vec<(u64, Said)>,
    // A root's watch.
    dirs: BTreeSet<String>,
    git: bool,
    coarse: bool,
    events: usize,
    // A harness folder's names watch.
    names: Vec<String>,
    unknown: bool,
    first: u64,
    last: u64,
}

impl Model {
    fn new(names_mode: bool) -> Self {
        Self {
            names_mode,
            timers: Timers::default(),
            now: 0,
            up: true,
            backoff: REARM_MS,
            said: Vec::new(),
            dirs: BTreeSet::new(),
            git: false,
            coarse: false,
            events: 0,
            names: Vec::new(),
            unknown: false,
            first: 0,
            last: 0,
        }
    }

    fn say(&mut self, said: Said) {
        self.said.push((self.now, said));
    }

    fn seen(&mut self, path: Option<&str>) {
        if !self.up {
            return;
        }
        if self.names_mode {
            let known = |names: &[String], name: &str| names.iter().any(|kept| kept == name);
            match path {
                Some(name) if known(&self.names, name) || self.names.len() < MOST_NAMES => {
                    if !self.unknown && !known(&self.names, name) {
                        self.names.push(name.to_owned());
                    }
                }
                _ => {
                    self.unknown = true;
                    self.names.clear();
                }
            }
            self.last = self.now;
            if !self.timers.has(Timer::Fire) {
                self.first = self.now;
                self.timers.set(self.due(), Timer::Fire);
            }
            return;
        }
        self.events += 1;
        match path {
            Some(path) if self.events <= MOST_EVENTS => {
                if !self.coarse {
                    let (dir, git) = place(path);
                    if let Some(dir) = dir {
                        self.dirs.insert(dir);
                    }
                    self.git |= git;
                    if self.dirs.len() > MOST_DIRS {
                        self.coarse = true;
                    }
                }
            }
            _ => self.coarse = true,
        }
        self.timers.clear(Timer::Quiet);
        self.timers.set(self.now + 100, Timer::Quiet);
        if !self.timers.has(Timer::Most) {
            self.timers.set(self.now + 1000, Timer::Most);
        }
    }

    fn due(&self) -> u64 {
        (self.first + 1000).min(self.last + 100)
    }

    fn flush(&mut self) {
        self.timers.clear(Timer::Quiet);
        self.timers.clear(Timer::Most);
        let coarse = std::mem::take(&mut self.coarse);
        self.events = 0;
        if !coarse && self.dirs.is_empty() && !self.git {
            return;
        }
        let mut dirs: Vec<String> = std::mem::take(&mut self.dirs).into_iter().collect();
        dirs.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        let git = std::mem::take(&mut self.git) || coarse;
        self.say(Said::Root((!coarse).then_some(dirs), git));
    }

    fn fire(&mut self) {
        if self.now < self.due() {
            self.timers.set(self.due(), Timer::Fire);
            return;
        }
        let said = (!self.unknown).then(|| std::mem::take(&mut self.names));
        self.names.clear();
        self.unknown = false;
        self.say(Said::Names(said));
    }

    fn lost(&mut self) {
        if self.names_mode {
            self.timers.clear(Timer::Fire);
            self.names.clear();
            self.unknown = false;
            self.say(Said::Names(None));
        } else {
            self.say(Said::Root(None, true));
        }
    }

    /// The watch that was up failed: what it would have seen is lost.
    fn failed(&mut self) {
        self.up = false;
        self.lost();
        self.rearm();
    }

    /// Opening it again later; a refusal comes here alone (down already, nothing more lost).
    fn rearm(&mut self) {
        if self.timers.has(Timer::Rearm) {
            return;
        }
        self.timers.set(self.now + self.backoff, Timer::Rearm);
        self.backoff = (self.backoff * 2).min(MOST_REARM_MS);
    }

    fn pass(&mut self, ms: u64, refuse: bool) {
        let until = self.now + ms;
        while let Some((at, timer)) = self.timers.next_by(until) {
            self.now = at;
            match timer {
                Timer::Quiet | Timer::Most => self.flush(),
                Timer::Fire => self.fire(),
                Timer::Rearm if refuse => self.rearm(),
                Timer::Rearm => {
                    self.up = true;
                    self.backoff = REARM_MS;
                    self.lost();
                }
            }
        }
        self.now = until;
    }
}

fn place(path: &str) -> (Option<String>, bool) {
    let parts: Vec<&str> = path.split('/').collect();
    if parts[0] == ".git" {
        return (
            None,
            !matches!(parts.get(1), Some(&("objects" | "subtree-cache"))),
        );
    }
    if parts[0] == ".hg" && parts.get(1) == Some(&"store") {
        return (None, false);
    }
    if let Some(at) = parts.iter().position(|&part| part == "node_modules")
        && parts.len() > at + 2
    {
        return (None, false);
    }
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    (Some(folder.to_owned()), false)
}

#[derive(Debug, Clone)]
enum Op {
    Event(Option<&'static str>),
    Many(usize, bool),
    Trickle(usize, u64),
    Fail,
    Refuse(bool),
    Pass(u64),
}

const PATHS: &[&str] = &[
    "a.rs",
    "src/a.rs",
    "src/deep/b.rs",
    ".git/HEAD",
    ".git/objects/x",
    ".git",
    "",
    "node_modules/pkg/lib/i.js",
    "node_modules/x",
    ".hg/store/y",
    "p/é.jsonl",
    "p/z.jsonl",
];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => prop::option::weighted(0.95, prop::sample::select(PATHS)).prop_map(Op::Event),
        // Around each limit: 64 folders, 1024 events, 1024 names.
        1 => (prop_oneof![60_usize..70, 1018_usize..1030], any::<bool>())
            .prop_map(|(n, distinct)| Op::Many(n, distinct)),
        // A burst that goes on past a second, an event every few milliseconds.
        1 => (5_usize..40, 1_u64..100).prop_map(|(n, gap)| Op::Trickle(n, gap)),
        1 => Just(Op::Fail),
        1 => any::<bool>().prop_map(Op::Refuse),
        6 => prop_oneof![0_u64..120, 0_u64..2500].prop_map(Op::Pass),
    ]
}

/// What was said, and at which millisecond.
type Trace = Vec<(u64, Said)>;

fn run(names_mode: bool, ops: &[Op]) -> (Trace, Trace) {
    let mut drive = Drive::new(48);
    let mut model = Model::new(names_mode);
    if names_mode {
        drive.watch_names("/root");
    } else {
        drive.watch("/root", 1);
    }
    let mut many = Vec::new();
    for op in ops {
        match *op {
            Op::Event(path) => {
                drive.seen("/root", path);
                model.seen(path);
            }
            Op::Many(n, distinct) => {
                many.clear();
                many.extend((0..n).map(|i| {
                    if distinct {
                        format!("d{i}/f")
                    } else {
                        "s/f".into()
                    }
                }));
                for path in &many {
                    drive.seen("/root", Some(path));
                    model.seen(Some(path));
                }
            }
            Op::Trickle(n, gap) => {
                for i in 0..n {
                    let path = PATHS[i % PATHS.len()];
                    drive.seen("/root", Some(path));
                    model.seen(Some(path));
                    drive.pass(gap);
                    model.pass(gap, drive.refuse);
                }
            }
            Op::Fail if model.up => {
                drive.fail("/root");
                model.failed();
            }
            Op::Fail => {}
            Op::Refuse(refuse) => drive.refuse = refuse,
            Op::Pass(ms) => {
                drive.pass(ms);
                model.pass(ms, drive.refuse);
            }
        }
    }
    drive.pass(3 * MOST_REARM_MS);
    model.pass(3 * MOST_REARM_MS, drive.refuse);
    let port = if names_mode {
        drive
            .names
            .into_iter()
            .map(|(at, _, names)| (at, Said::Names(names)))
            .collect()
    } else {
        drive
            .heard
            .into_iter()
            .map(|(at, _, c)| (at, Said::Root(c.dirs, c.git)))
            .collect()
    };
    (port, model.said)
}

proptest! {
    #![proptest_config(super::config(512))]

    /// A root's watch says what the model's says, when it says it.
    #[test]
    fn a_roots_changes_are_the_models(ops in prop::collection::vec(op(), 0..50)) {
        let (port, model) = run(false, &ops);
        prop_assert_eq!(port, model);
    }

    /// A harness folder's watch says what the model's says, when it says it.
    #[test]
    fn a_folders_names_are_the_models(ops in prop::collection::vec(op(), 0..50)) {
        let (port, model) = run(true, &ops);
        prop_assert_eq!(port, model);
    }
}

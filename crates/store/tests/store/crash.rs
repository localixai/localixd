//! Crash safety: a writer killed (SIGKILL) at a moment it does not choose leaves a file that
//! opens, holding exactly the state after some whole number of its calls, never part of one (a
//! page's `records` keeps all its ids or none), and
//! never fewer calls than it had finished when it was killed (a write that returned is kept).
//!
//! The writer is this test binary run again as `crash::child`, which opens the store and makes a
//! seeded script of calls, printing `done <n>` after each returns. The parent reads up to the
//! `n` it chose, kills the child, opens the file and finds the `j >= n` whose model state it
//! holds. Kills land wherever the child is: in a transaction, in a commit, in the first open's
//! schema (the trials that kill on `opening`), or between calls.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use localixd_store::SqliteStore;
use rusqlite::Connection;

use super::port::{FullStore, HarnessFacts, harness, key};

const DB: &str = "LOCALIXD_STORE_CRASH_DB";
const SEED: &str = "LOCALIXD_STORE_CRASH_SEED";
const CALLS: usize = 400;
const TRIALS: u64 = 40;
const HARNESSES: [&str; 2] = ["h-a", "h-b"];

/// A small seeded generator (SplitMix64): the parent and the child make one script from a seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }
}

type Pair = (&'static str, String);

#[derive(Debug, Clone)]
enum Call {
    IdFor(Pair, String),
    /// A list page: its keys' ids, made in one transaction.
    Records(Vec<(Pair, String)>),
    Rename(Pair, String),
    Remove(Pair),
    Rebind(Pair, Pair),
    SaveFacts(&'static str, String),
}

fn script(seed: u64) -> Vec<Call> {
    let mut rng = Rng(seed);
    let pair = |rng: &mut Rng| (HARNESSES[rng.below(2)], format!("s{}", rng.below(8)));
    (0..CALLS)
        .map(|n| match rng.below(10) {
            0..=2 => Call::IdFor(pair(&mut rng), format!("/cwd/{n}")),
            3 => {
                let size = 1 + rng.below(6);
                Call::Records(
                    (0..size)
                        .map(|_| (pair(&mut rng), format!("/cwd/{n}")))
                        .collect(),
                )
            }
            4 | 5 => Call::Rename(pair(&mut rng), format!("title {n}")),
            6 => Call::Remove(pair(&mut rng)),
            7 => Call::Rebind(pair(&mut rng), pair(&mut rng)),
            _ => Call::SaveFacts(HARNESSES[rng.below(2)], format!("v{n}")),
        })
        .collect()
}

/// What the file holds, by harness session (ids are random, so they are left out): folder and
/// title of each session, and the facts' `optionsAt` of each harness.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct State {
    sessions: BTreeMap<(String, String), (String, Option<String>)>,
    facts: BTreeMap<String, String>,
}

impl State {
    fn apply(&mut self, call: &Call) {
        let key = |(h, s): &Pair| ((*h).to_owned(), s.clone());
        match call {
            Call::IdFor(pair, cwd) => {
                self.sessions
                    .entry(key(pair))
                    .or_insert_with(|| (cwd.clone(), None));
            }
            Call::Records(page) => {
                for (pair, cwd) in page {
                    self.apply(&Call::IdFor(pair.clone(), cwd.clone()));
                }
            }
            Call::Rename(pair, title) => {
                if let Some(session) = self.sessions.get_mut(&key(pair)) {
                    session.1 = Some(title.clone());
                }
            }
            Call::Remove(pair) => {
                self.sessions.remove(&key(pair));
            }
            Call::Rebind(from, to) => {
                let free = !self.sessions.contains_key(&key(to));
                if free && let Some(session) = self.sessions.remove(&key(from)) {
                    self.sessions.insert(key(to), session);
                }
            }
            Call::SaveFacts(h, at) => {
                self.facts.insert((*h).to_owned(), at.clone());
            }
        }
    }
}

fn make(store: &mut SqliteStore, call: &Call) {
    let find = |store: &SqliteStore, (h, s): &Pair| store.find(&harness(h), s).unwrap();
    match call {
        Call::IdFor((h, s), cwd) => {
            let _id = store.id_for(&harness(h), s, cwd).unwrap();
        }
        Call::Records(page) => {
            let keys: Vec<_> = page.iter().map(|((h, s), cwd)| key(h, s, cwd)).collect();
            let _records = store.records(&keys).unwrap();
        }
        Call::Rename(pair, title) => {
            if let Some(id) = find(store, pair) {
                store.rename(&id, title).unwrap();
            }
        }
        Call::Remove(pair) => {
            if let Some(id) = find(store, pair) {
                store.remove(&id).unwrap();
            }
        }
        Call::Rebind(from, (h, s)) => {
            if let Some(id) = find(store, from) {
                // A taken harness session is refused and changes nothing, as in the model.
                let _taken = store.rebind(&id, &harness(h), s);
            }
        }
        Call::SaveFacts(h, at) => {
            let change = HarnessFacts {
                options_at: Some(at.clone()),
                ..HarnessFacts::default()
            };
            FullStore::save_facts(store, &harness(h), &change).unwrap();
        }
    }
}

/// The writer, when the parent runs this binary as it; otherwise nothing.
#[test]
fn child() {
    let (Ok(path), Ok(seed)) = (std::env::var(DB), std::env::var(SEED)) else {
        return;
    };
    let calls = script(seed.parse().unwrap());
    println!("opening");
    let mut store = SqliteStore::open(Path::new(&path)).unwrap();
    for (n, call) in calls.iter().enumerate() {
        make(&mut store, call);
        println!("done {}", n + 1);
    }
}

fn state_on_disk(path: &Path) -> State {
    let store = SqliteStore::open(path).expect("a killed writer's file must open");
    let mut state = State::default();
    let conn = Connection::open(path).unwrap();
    let mut rows = conn
        .prepare("select harness, harness_session, cwd, title from sessions")
        .unwrap();
    for row in rows
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))
        .unwrap()
    {
        let (key, value) = row.unwrap();
        state.sessions.insert(key, value);
    }
    for h in HARNESSES {
        if let Some(at) = FullStore::facts(&store, &harness(h)).unwrap().options_at {
            state.facts.insert(h.to_owned(), at);
        }
    }
    state
}

#[test]
fn a_killed_writer_leaves_the_state_after_whole_calls() {
    let mut picks = Rng(0x10ca_11cd);
    for seed in 0..TRIALS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.db");
        // A quarter of the trials kill during the first open; the rest after `after` calls.
        let after = if seed % 4 == 0 {
            0
        } else {
            1 + picks.below(CALLS - 1)
        };
        let mut writer = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash::child", "--nocapture", "--test-threads=1"])
            .env(DB, &path)
            .env(SEED, seed.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let wanted = if after == 0 {
            "opening".to_owned()
        } else {
            format!("done {after}")
        };
        // libtest prints the first line after its own `test crash::child ... `.
        // The pipe stays open until the writer is dead: a closed one would stop it at its next
        // line instead of wherever the kill lands.
        let mut lines = BufReader::new(writer.stdout.take().unwrap()).lines();
        let reached = lines
            .by_ref()
            .map(Result::unwrap)
            .any(|line| line.ends_with(&wanted));
        writer.kill().unwrap();
        writer.wait().unwrap();
        drop(lines);
        assert!(reached, "seed {seed}: the writer stopped before {wanted:?}");

        let found = state_on_disk(&path);
        let mut model = State::default();
        let calls = script(seed);
        let mut whole = (after == 0 && found == model).then_some(0);
        for (n, call) in calls.iter().enumerate() {
            model.apply(call);
            if n + 1 >= after && found == model {
                whole = Some(n + 1);
                break;
            }
        }
        assert!(
            whole.is_some(),
            "seed {seed}, killed after {after}: a state no whole calls give"
        );
    }
}

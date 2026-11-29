//! V1: any sequence of the port's calls (a page's `records` among them, so a batch answers as
//! `id_for` one key at a time does, for any order and any repeats), with the file closed and opened again at any point,
//! gives the same answers from the SQLite store as from the model (`FakeStore`, two
//! `BTreeMap`s), and the same whole state after every call. Ids are random in one and counted in
//! the other, so they are compared through the pairing the calls build: a new id on one side is
//! new on the other, and a known id is the one it was paired with.

use std::collections::BTreeMap;

use localixd_contracts::acp::{AuthMethod, AuthMethodAgent, SessionConfigOption};
use localixd_contracts::ids::SessionId;
use localixd_contracts::store::{SessionKey, SessionRecord};
use localixd_store::SqliteStore;
use proptest::prelude::*;
use tempfile::TempDir;

use super::fake::FakeStore;
use super::port::{FullStore, HarnessFacts, harness, key};

const HARNESSES: &[&str] = &["claude-code", "codex", "x-1"];
const SESSIONS: &[&str] = &["a", "b", "c", "d", "e"];
const CWDS: &[&str] = &["/p", "/q"];
const TITLES: &[&str] = &["One", "Two", ""];

/// An id a call names: one already made (by index, wrapping), or one neither store made.
#[derive(Debug, Clone)]
enum Pick {
    Known(usize),
    Unknown,
}

#[derive(Debug, Clone)]
enum Call {
    IdFor(usize, usize, usize),
    Records(Vec<(usize, usize, usize)>),
    Find(usize, usize),
    Get(Pick),
    Rebind(Pick, usize, usize),
    Keep(Pick),
    Remove(Pick),
    Rename(Pick, usize),
    Facts(usize),
    SaveFacts(usize, HarnessFacts),
    Reopen,
}

fn facts() -> impl Strategy<Value = HarnessFacts> {
    let option = (0..3_usize, any::<bool>())
        .prop_map(|(n, on)| SessionConfigOption::boolean(format!("opt-{n}"), "Option", on));
    let method = (0..2_usize)
        .prop_map(|n| AuthMethod::Agent(AuthMethodAgent::new(format!("m-{n}"), "Sign in")));
    (
        prop::option::of(prop::collection::vec(option, 0..3)),
        prop::option::of(prop::sample::select(vec!["1.0.0", "2.0.0"])),
        prop::option::of(prop::collection::vec(method, 0..2)),
    )
        .prop_map(|(options, at, auth_methods)| HarnessFacts {
            options,
            options_at: at.map(str::to_owned),
            auth_methods,
        })
}

fn pick() -> impl Strategy<Value = Pick> {
    prop_oneof![9 => any::<usize>().prop_map(Pick::Known), 1 => Just(Pick::Unknown)]
}

fn call() -> impl Strategy<Value = Call> {
    let h = 0..HARNESSES.len();
    let s = 0..SESSIONS.len();
    prop_oneof![
        6 => (h.clone(), s.clone(), 0..CWDS.len()).prop_map(|(h, s, c)| Call::IdFor(h, s, c)),
        4 => prop::collection::vec((h.clone(), s.clone(), 0..CWDS.len()), 0..8).prop_map(Call::Records),
        2 => (h.clone(), s.clone()).prop_map(|(h, s)| Call::Find(h, s)),
        2 => pick().prop_map(Call::Get),
        3 => (pick(), h.clone(), s).prop_map(|(p, h, s)| Call::Rebind(p, h, s)),
        2 => pick().prop_map(Call::Keep),
        2 => pick().prop_map(Call::Remove),
        2 => (pick(), 0..TITLES.len()).prop_map(|(p, t)| Call::Rename(p, t)),
        1 => h.clone().prop_map(Call::Facts),
        3 => (h, facts()).prop_map(|(h, f)| Call::SaveFacts(h, f)),
        1 => Just(Call::Reopen),
    ]
}

/// The SQLite store on a file that may be closed and opened again.
struct OnDisk {
    dir: TempDir,
    store: Option<SqliteStore>,
}

impl OnDisk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Some(SqliteStore::open(&dir.path().join("daemon.db")).unwrap());
        Self { dir, store }
    }
    fn store(&mut self) -> &mut SqliteStore {
        self.store.as_mut().unwrap()
    }
    fn reopen(&mut self) {
        self.store.take().unwrap().close().unwrap();
        self.store = Some(SqliteStore::open(&self.dir.path().join("daemon.db")).unwrap());
    }
}

/// The model's ids paired with SQLite's, both ways.
#[derive(Default)]
struct Pairs {
    order: Vec<SessionId>,
    to_sqlite: BTreeMap<SessionId, SessionId>,
}

impl Pairs {
    /// Pairs an id the model made with SQLite's: a seen session keeps its id, a new one takes
    /// an id never given before.
    fn meet(&mut self, made: SessionId, id: SessionId) -> Result<(), TestCaseError> {
        if let Some(paired) = self.to_sqlite.get(&made) {
            prop_assert_eq!(paired, &id, "a seen session got another id");
        } else {
            prop_assert!(
                !self.to_sqlite.values().any(|known| known == &id),
                "id reused"
            );
            self.order.push(made.clone());
            self.to_sqlite.insert(made, id);
        }
        Ok(())
    }
    fn pick(&self, pick: &Pick) -> (SessionId, SessionId) {
        let unknown = || SessionId::new("unknown".to_owned());
        match pick {
            Pick::Known(n) if !self.order.is_empty() => {
                let model = self.order[n % self.order.len()].clone();
                let sqlite = self.to_sqlite[&model].clone();
                (model, sqlite)
            }
            Pick::Known(_) | Pick::Unknown => (unknown(), unknown()),
        }
    }
    fn translate(&self, id: Option<SessionId>) -> Option<SessionId> {
        id.map(|id| self.to_sqlite[&id].clone())
    }
    fn record(&self, record: Option<SessionRecord>) -> Option<SessionRecord> {
        record.map(|r| SessionRecord {
            id: self.to_sqlite[&r.id].clone(),
            ..r
        })
    }
}

fn run(calls: &[Call]) -> Result<(), TestCaseError> {
    let mut model = FakeStore::default();
    let mut disk = OnDisk::new();
    let mut pairs = Pairs::default();
    for call in calls {
        match call {
            Call::IdFor(h, s, c) => {
                let (h, s, c) = (harness(HARNESSES[*h]), SESSIONS[*s], CWDS[*c]);
                let made = model.id_for(&h, s, c).unwrap();
                let id = disk.store().id_for(&h, s, c).unwrap();
                pairs.meet(made, id)?;
            }
            Call::Records(picked) => {
                let keys: Vec<SessionKey> = picked
                    .iter()
                    .map(|(h, s, c)| key(HARNESSES[*h], SESSIONS[*s], CWDS[*c]))
                    .collect();
                let made = model.records(&keys).unwrap();
                let got = disk.store().records(&keys).unwrap();
                prop_assert_eq!(made.len(), got.len());
                for (made, got) in made.into_iter().zip(got) {
                    pairs.meet(made.id.clone(), got.id.clone())?;
                    prop_assert_eq!(pairs.record(Some(made)), Some(got));
                }
            }
            Call::Find(h, s) => {
                let h = harness(HARNESSES[*h]);
                let expected = pairs.translate(model.find(&h, SESSIONS[*s]).unwrap());
                prop_assert_eq!(disk.store().find(&h, SESSIONS[*s]).unwrap(), expected);
            }
            Call::Get(p) => {
                let (m, d) = pairs.pick(p);
                prop_assert_eq!(
                    disk.store().get(&d).unwrap(),
                    pairs.record(model.get(&m).unwrap())
                );
            }
            Call::Rebind(p, h, s) => {
                let (ours, theirs) = pairs.pick(p);
                let (h, s) = (harness(HARNESSES[*h]), SESSIONS[*s]);
                let expected = model.rebind(&ours, &h, s);
                prop_assert_eq!(FullStore::rebind(disk.store(), &theirs, &h, s), expected);
            }
            Call::Keep(p) => {
                let (m, d) = pairs.pick(p);
                prop_assert_eq!(FullStore::keep(disk.store(), &d), model.keep(&m));
            }
            Call::Remove(p) => {
                let (m, d) = pairs.pick(p);
                prop_assert_eq!(FullStore::remove(disk.store(), &d), model.remove(&m));
            }
            Call::Rename(p, t) => {
                let (m, d) = pairs.pick(p);
                let expected = model.rename(&m, TITLES[*t]);
                prop_assert_eq!(FullStore::rename(disk.store(), &d, TITLES[*t]), expected);
            }
            Call::Facts(h) => {
                let h = harness(HARNESSES[*h]);
                prop_assert_eq!(FullStore::facts(disk.store(), &h), model.facts(&h));
            }
            Call::SaveFacts(h, change) => {
                let h = harness(HARNESSES[*h]);
                let expected = model.save_facts(&h, change);
                prop_assert_eq!(FullStore::save_facts(disk.store(), &h, change), expected);
            }
            Call::Reopen => disk.reopen(),
        }
        same_state(&model, &mut disk, &pairs)?;
    }
    Ok(())
}

/// Every id ever made reads the same from both, and so does every harness's facts.
fn same_state(model: &FakeStore, disk: &mut OnDisk, pairs: &Pairs) -> Result<(), TestCaseError> {
    for id in &pairs.order {
        let expected = pairs.record(model.get(id).unwrap());
        prop_assert_eq!(disk.store().get(&pairs.to_sqlite[id]).unwrap(), expected);
    }
    for name in HARNESSES {
        let h = harness(name);
        prop_assert_eq!(FullStore::facts(disk.store(), &h), model.facts(&h));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn sqlite_answers_as_the_model_does(calls in prop::collection::vec(call(), 1..40)) {
        run(&calls)?;
    }
}

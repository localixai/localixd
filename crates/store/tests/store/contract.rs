//! The port's contract suite: what every store does, run on each one (the fake, SQLite in memory,
//! SQLite on disk). The first four cases are the store's basic promises; the rest pin what those
//! leave implicit.

use localixd_contracts::acp::{AuthMethod, AuthMethodAgent, SessionConfigOption};
use localixd_contracts::ids::SessionId;
use localixd_contracts::store::SessionRecord;

use super::port::{Failure, FullStore, HarnessFacts, harness, key};

fn one_stable_id_per_harness_session(store: &mut impl FullStore) {
    let claude = harness("claude-code");
    let id = store.id_for(&claude, "sess-one", "/tmp/p").unwrap();
    assert_eq!(store.id_for(&claude, "sess-one", "/tmp/p").unwrap(), id);
    assert_ne!(
        store
            .id_for(&harness("codex"), "sess-one", "/tmp/p")
            .unwrap(),
        id
    );
    assert!(!id.as_str().contains("claude") && !id.as_str().contains("sess-one"));
    let record = SessionRecord {
        id: id.clone(),
        harness: claude,
        harness_session: "sess-one".to_owned(),
        cwd: "/tmp/p".to_owned(),
        title: None,
        kept: false,
    };
    assert_eq!(store.get(&id).unwrap(), Some(record));
}

/// A session made by `id_for` is not kept by its harness until `keep`; one a page of the
/// harness's list makes is kept; a rebind points at a session its harness does not keep yet.
fn keeps_what_the_harness_keeps(store: &mut impl FullStore) {
    let made = store.id_for(&harness("codex"), "new", "/p").unwrap();
    assert!(!store.get(&made).unwrap().unwrap().kept);
    store.keep(&made).unwrap();
    assert!(store.get(&made).unwrap().unwrap().kept);
    let listed = store.records(&[key("codex", "listed", "/p")]).unwrap();
    assert!(listed[0].kept);
    assert!(store.get(&listed[0].id).unwrap().unwrap().kept);
    assert!(store.records(&[key("codex", "new", "/p")]).unwrap()[0].kept);
    store.rebind(&made, &harness("codex"), "again").unwrap();
    assert!(!store.get(&made).unwrap().unwrap().kept);
    store.keep(&SessionId::new("never-made".into())).unwrap();
}

fn rebinds_and_forgets(store: &mut impl FullStore) {
    let id = store
        .id_for(&harness("claude-code"), "abc", "/tmp/p")
        .unwrap();
    store.rebind(&id, &harness("codex"), "thr_1").unwrap();
    assert_eq!(store.get(&id).unwrap().unwrap().harness, harness("codex"));
    assert_eq!(
        store.id_for(&harness("codex"), "thr_1", "/tmp/p").unwrap(),
        id
    );
    assert_eq!(store.find(&harness("claude-code"), "abc").unwrap(), None);
    store.remove(&id).unwrap();
    assert_eq!(store.get(&id).unwrap(), None);
    assert_eq!(store.find(&harness("codex"), "thr_1").unwrap(), None);
}

fn merges_facts_per_harness(store: &mut impl FullStore) {
    let codex = harness("codex");
    assert_eq!(store.facts(&codex).unwrap(), HarnessFacts::default());
    let options = vec![SessionConfigOption::boolean("fast", "Fast", true)];
    let with_options = HarnessFacts {
        options: Some(options.clone()),
        ..HarnessFacts::default()
    };
    store.save_facts(&codex, &with_options).unwrap();
    let methods = vec![AuthMethod::Agent(AuthMethodAgent::new("login", "Log in"))];
    let with_methods = HarnessFacts {
        auth_methods: Some(methods.clone()),
        ..HarnessFacts::default()
    };
    store.save_facts(&codex, &with_methods).unwrap();
    let both = HarnessFacts {
        options: Some(options),
        options_at: None,
        auth_methods: Some(methods),
    };
    assert_eq!(store.facts(&codex).unwrap(), both);
    assert_eq!(
        store.facts(&harness("claude-code")).unwrap(),
        HarnessFacts::default()
    );
}

fn keeps_a_title(store: &mut impl FullStore) {
    let id = store.id_for(&harness("codex"), "a", "/p").unwrap();
    assert_eq!(store.get(&id).unwrap().unwrap().title, None);
    store.rename(&id, "Mine").unwrap();
    assert_eq!(
        store.get(&id).unwrap().unwrap().title.as_deref(),
        Some("Mine")
    );
    // A rebind moves the id, and the title the person gave stays with it.
    store.rebind(&id, &harness("codex"), "b").unwrap();
    assert_eq!(
        store.get(&id).unwrap().unwrap().title.as_deref(),
        Some("Mine")
    );
}

fn refuses_a_rebind_onto_another_ids_session(store: &mut impl FullStore) {
    let first = store.id_for(&harness("codex"), "a", "/p").unwrap();
    let second = store.id_for(&harness("codex"), "b", "/p").unwrap();
    assert_eq!(
        store.rebind(&second, &harness("codex"), "a"),
        Err(Failure::Taken)
    );
    assert_eq!(store.get(&second).unwrap().unwrap().harness_session, "b");
    // Onto its own session is no change, and no refusal.
    store.rebind(&first, &harness("codex"), "a").unwrap();
    assert_eq!(store.find(&harness("codex"), "a").unwrap(), Some(first));
}

fn leaves_unknown_ids_alone(store: &mut impl FullStore) {
    let kept = store.id_for(&harness("codex"), "a", "/p").unwrap();
    let unknown = SessionId::new("00000000-0000-4000-8000-000000000000".to_owned());
    store.rename(&unknown, "x").unwrap();
    store.rebind(&unknown, &harness("codex"), "z").unwrap();
    store.remove(&unknown).unwrap();
    assert_eq!(store.get(&unknown).unwrap(), None);
    assert_eq!(store.find(&harness("codex"), "z").unwrap(), None);
    assert!(store.get(&kept).unwrap().is_some());
}

fn a_removed_session_seen_again_gets_a_new_id(store: &mut impl FullStore) {
    let first = store.id_for(&harness("codex"), "a", "/p").unwrap();
    store.remove(&first).unwrap();
    let second = store.id_for(&harness("codex"), "a", "/q").unwrap();
    assert_ne!(first, second);
    assert_eq!(store.get(&second).unwrap().unwrap().cwd, "/q");
}

fn the_first_folder_stays(store: &mut impl FullStore) {
    let id = store.id_for(&harness("codex"), "a", "/first").unwrap();
    assert_eq!(store.id_for(&harness("codex"), "a", "/second").unwrap(), id);
    assert_eq!(store.get(&id).unwrap().unwrap().cwd, "/first");
}

fn an_empty_change_keeps_the_facts(store: &mut impl FullStore) {
    let codex = harness("codex");
    let facts = HarnessFacts {
        options_at: Some("1.2.3".to_owned()),
        ..HarnessFacts::default()
    };
    store.save_facts(&codex, &facts).unwrap();
    store.save_facts(&codex, &HarnessFacts::default()).unwrap();
    assert_eq!(store.facts(&codex).unwrap(), facts);
    // An empty list is a value: it replaces what was kept.
    let none = HarnessFacts {
        options: Some(Vec::new()),
        ..HarnessFacts::default()
    };
    store.save_facts(&codex, &none).unwrap();
    assert_eq!(store.facts(&codex).unwrap().options, Some(Vec::new()));
    assert_eq!(
        store.facts(&codex).unwrap().options_at.as_deref(),
        Some("1.2.3")
    );
}

fn keeps_text_as_given(store: &mut impl FullStore) {
    let odd = "Sess 'one'; drop table sessions; --\u{1f600}\0";
    let id = store
        .id_for(&harness("codex"), odd, "/p/with space/é")
        .unwrap();
    store.rename(&id, odd).unwrap();
    let record = store.get(&id).unwrap().unwrap();
    assert_eq!(
        (record.harness_session.as_str(), record.title.as_deref()),
        (odd, Some(odd))
    );
    assert_eq!(record.cwd, "/p/with space/é");
    assert_eq!(store.find(&harness("codex"), odd).unwrap(), Some(id));
}

/// A page's records come in the order asked; a key repeated gets one id, a session seen before
/// keeps its id, folder and title; and each id is the one `id_for` gives after.
fn a_page_keeps_order_and_one_id_per_session(store: &mut impl FullStore) {
    let seen = store.id_for(&harness("codex"), "c", "/first").unwrap();
    store.rename(&seen, "Kept").unwrap();
    let keys = [
        key("codex", "a", "/p"),
        key("claude-code", "a", "/p"),
        key("codex", "a", "/q"),
        key("codex", "c", "/p"),
    ];
    let records = store.records(&keys).unwrap();
    let ids: Vec<&SessionId> = records.iter().map(|r| &r.id).collect();
    assert_eq!(records.len(), 4);
    assert_eq!(ids[0], ids[2], "a repeated key got two ids");
    assert_ne!(ids[0], ids[1]);
    assert_eq!(ids[3], &seen);
    assert_eq!(
        (records[2].cwd.as_str(), records[3].cwd.as_str()),
        ("/p", "/first")
    );
    assert_eq!(records[3].title.as_deref(), Some("Kept"));
    for (key, record) in keys.iter().zip(&records) {
        let again = store.id_for(&key.harness, &key.harness_session, &key.cwd);
        assert_eq!(again.unwrap(), record.id);
        assert_eq!(store.get(&record.id).unwrap().as_ref(), Some(record));
    }
    assert_eq!(store.records(&[]).unwrap(), Vec::new());
}

/// Every case, each on a fresh store `$make` returns (with anything it must keep alive).
macro_rules! contract {
    ($backend:ident, $make:expr) => {
        mod $backend {
            contract!(@cases $make; one_stable_id_per_harness_session, keeps_what_the_harness_keeps, rebinds_and_forgets,
                merges_facts_per_harness, keeps_a_title, refuses_a_rebind_onto_another_ids_session,
                leaves_unknown_ids_alone, a_removed_session_seen_again_gets_a_new_id,
                the_first_folder_stays, an_empty_change_keeps_the_facts, keeps_text_as_given,
                a_page_keeps_order_and_one_id_per_session);
        }
    };
    (@cases $make:expr; $($case:ident),*) => {
        $(
            #[test]
            fn $case() {
                let (mut store, _keep) = $make;
                super::$case(&mut store);
            }
        )*
    };
}

contract!(fake, (super::super::fake::FakeStore::default(), ()));
contract!(
    sqlite_in_memory,
    (localixd_store::SqliteStore::open_in_memory().unwrap(), ())
);
contract!(sqlite_on_disk, {
    let dir = tempfile::tempdir().unwrap();
    (
        localixd_store::SqliteStore::open(&dir.path().join("daemon.db")).unwrap(),
        dir,
    )
});

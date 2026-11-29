//! A `daemon.db` in the store's format (`tests/fixtures/recorded-format.db`: `STORE_VERSION` 5,
//! the tables `sessions` and `harness_facts`, WAL) opens here with every id, record and fact as
//! `tests/fixtures/recorded-format.json` says it reads back: a machine's file keeps every session
//! id a client holds across a new build, and the facts' validity rule agrees with the typed
//! reading here, damaged rows included (a row that is not JSON, a row of the wrong shape).
//!
//! The file holds three sessions (one titled, one rebound to another harness's session and so not
//! kept by it, two kept), one
//! removed, facts for two harnesses (options learned at a version, sign-in methods, saved in two
//! steps) and two rows damaged by hand. It is the format's contract: a change to the format is a
//! new [`STORE_VERSION`](localixd_store::STORE_VERSION) and a new recorded file, made by hand
//! and reviewed (`tests/fixtures/README.md`).

use std::fs;
use std::path::Path;

use localixd_contracts::ids::SessionId;
use localixd_store::SqliteStore;
use serde_json::Value;

use super::port::{FullStore, harness};

fn fixtures() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

/// The recorded answers, and the store opened on a copy of the recorded file.
fn opened() -> (Value, SqliteStore, tempfile::TempDir) {
    let expected: Value =
        serde_json::from_slice(&fs::read(fixtures().join("recorded-format.json")).unwrap())
            .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("daemon.db");
    fs::copy(fixtures().join("recorded-format.db"), &path).unwrap();
    (expected, SqliteStore::open(&path).unwrap(), dir)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

#[test]
fn every_session_reads_as_recorded() {
    let (expected, mut store, _dir) = opened();
    for recorded in expected["sessions"].as_array().unwrap() {
        let id = SessionId::new(text(recorded, "id").to_owned());
        let record = store.get(&id).unwrap().unwrap();
        assert_eq!(record.harness.as_str(), text(recorded, "harness"));
        assert_eq!(record.harness_session, text(recorded, "harnessSession"));
        assert_eq!(record.cwd, text(recorded, "cwd"));
        assert_eq!(record.title.as_deref(), recorded["title"].as_str());
        assert_eq!(Some(record.kept), recorded["kept"].as_bool());
        // The id stays the harness session's: seen again, it is not made anew.
        let again = store
            .id_for(&record.harness, &record.harness_session, "/elsewhere")
            .unwrap();
        assert_eq!(again, id);
    }
    let removed = SessionId::new(text(&expected, "removed").to_owned());
    assert_eq!(store.get(&removed).unwrap(), None);
}

#[test]
fn every_harness_has_the_recorded_facts() {
    let (expected, store, _dir) = opened();
    for (name, recorded) in expected["facts"].as_object().unwrap() {
        let facts = FullStore::facts(&store, &harness(name)).unwrap();
        assert_eq!(&serde_json::to_value(&facts).unwrap(), recorded, "{name}");
    }
}

#[test]
fn a_recorded_file_takes_new_writes() {
    let (_expected, mut store, dir) = opened();
    let id = store.id_for(&harness("codex"), "new", "/p").unwrap();
    store.close().unwrap();
    let again = SqliteStore::open(&dir.path().join("daemon.db")).unwrap();
    assert_eq!(again.get(&id).unwrap().unwrap().harness_session, "new");
}

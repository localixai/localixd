//! The store on disk: readable by the person alone, marked
//! with its version, kept across opens, a file of another format refused untouched; and the
//! tables made all at once or not at all.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use localixd_contracts::store::{Store, StoreError};
use localixd_store::{Error, STORE_VERSION, SqliteStore};
use rusqlite::Connection;
use tempfile::TempDir;

use super::port::{FullStore, HarnessFacts, harness};

fn store_path() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("daemon.db");
    (dir, path)
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn version(path: &Path) -> i32 {
    let conn = Connection::open(path).unwrap();
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn tables(path: &Path) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut names = conn
        .prepare("select name from sqlite_master where type = 'table' order by name")
        .unwrap();
    names
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn is_readable_by_the_person_alone_with_its_wal_files() {
    let (_dir, path) = store_path();
    let mut store = SqliteStore::open(&path).unwrap();
    store.id_for(&harness("codex"), "thr_1", "/tmp/p").unwrap();
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        assert!(file.exists(), "{}", file.display());
        assert_eq!(mode(&file), 0o600, "{}", file.display());
    }
    store.close().unwrap();
}

#[test]
fn narrows_a_file_that_was_open_to_others() {
    let (_dir, path) = store_path();
    fs::write(&path, b"").unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    SqliteStore::open(&path).unwrap().close().unwrap();
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn marks_a_new_file_with_its_version_and_keeps_data_across_opens() {
    let (_dir, path) = store_path();
    let mut first = SqliteStore::open(&path).unwrap();
    let id = first
        .id_for(&harness("claude-code"), "abc", "/tmp/p")
        .unwrap();
    let facts = HarnessFacts {
        options_at: Some("2.1.0".to_owned()),
        ..HarnessFacts::default()
    };
    FullStore::save_facts(&mut first, &harness("claude-code"), &facts).unwrap();
    first.close().unwrap();
    assert_eq!(u32::try_from(version(&path)).unwrap(), STORE_VERSION);
    let mut second = SqliteStore::open(&path).unwrap();
    assert_eq!(second.get(&id).unwrap().unwrap().harness_session, "abc");
    assert_eq!(
        second
            .id_for(&harness("claude-code"), "abc", "/tmp/p")
            .unwrap(),
        id
    );
    assert_eq!(
        FullStore::facts(&second, &harness("claude-code")).unwrap(),
        facts
    );
    second.close().unwrap();
    assert_eq!(u32::try_from(version(&path)).unwrap(), STORE_VERSION);
}

#[test]
fn refuses_a_file_of_another_format_saying_how_to_start_again() {
    let known = i32::try_from(STORE_VERSION).unwrap();
    for other in [known - 1, known + 1, -1] {
        let (_dir, path) = store_path();
        SqliteStore::open(&path).unwrap().close().unwrap();
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", other)
            .unwrap();
        let error = SqliteStore::open(&path).unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains(&format!(
                "has store version {other}; this daemon reads version {STORE_VERSION} only"
            )),
            "{text}"
        );
        assert!(text.contains("Move the file away"), "{text}");
        assert!(matches!(error, Error::Version { found, .. } if found == other));
        assert_eq!(version(&path), other, "the refused file was changed");
    }
}

#[test]
fn the_port_reports_a_refused_version_typed() {
    let (_dir, path) = store_path();
    SqliteStore::open(&path).unwrap().close().unwrap();
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 6)
        .unwrap();
    let error = StoreError::from(SqliteStore::open(&path).unwrap_err());
    assert!(matches!(
        error,
        StoreError::Version {
            found: 6,
            expected: STORE_VERSION
        }
    ));
}

/// "Interrupted between statements", made to happen: a file whose second table already exists
/// fails the schema after the first `create table` ran. The transaction takes the first back, so
/// the file is as it was: no `sessions`, version 0. Without it, `sessions` would stay behind with
/// no version, and every later open would fail on it.
#[test]
fn a_schema_that_fails_part_way_leaves_the_file_as_it_was() {
    let (_dir, path) = store_path();
    Connection::open(&path)
        .unwrap()
        .execute_batch("create table harness_facts (x)")
        .unwrap();
    let error = SqliteStore::open(&path).unwrap_err();
    assert!(
        matches!(
            error,
            Error::Sqlite {
                op: "make the tables",
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(tables(&path), vec!["harness_facts".to_owned()]);
    assert_eq!(version(&path), 0);
}

#[test]
fn a_file_that_is_not_a_database_is_refused() {
    let (_dir, path) = store_path();
    fs::write(
        &path,
        b"this is not sqlite, just text long enough to be a header......",
    )
    .unwrap();
    let error = SqliteStore::open(&path).unwrap_err();
    assert!(matches!(error, Error::Sqlite { .. }), "{error}");
}

#[test]
fn serves_the_port_contracts_names_today() {
    fn is_send<T: Send>() {}
    is_send::<SqliteStore>();
    let mut store = SqliteStore::open_in_memory().unwrap();
    let id = Store::id_for(&mut store, &harness("codex"), "a", "/p").unwrap();
    assert_eq!(Store::get(&store, &id).unwrap().unwrap().cwd, "/p");
}

#[test]
fn a_damaged_facts_row_reads_as_nothing_known() {
    let (_dir, path) = store_path();
    let mut store = SqliteStore::open(&path).unwrap();
    let codex = harness("codex");
    let facts = HarnessFacts {
        options_at: Some("1".to_owned()),
        ..HarnessFacts::default()
    };
    FullStore::save_facts(&mut store, &codex, &facts).unwrap();
    let conn = Connection::open(&path).unwrap();
    for damaged in [
        "{",
        "[]",
        "{\"options\":[{\"name\":\"no id\"}]}",
        "{\"optionsAt\":1}",
    ] {
        conn.execute("update harness_facts set facts = ?1", [damaged])
            .unwrap();
        assert_eq!(
            FullStore::facts(&store, &codex).unwrap(),
            HarnessFacts::default(),
            "{damaged}"
        );
        // A save over a damaged row starts from nothing known.
        FullStore::save_facts(&mut store, &codex, &facts).unwrap();
        assert_eq!(FullStore::facts(&store, &codex).unwrap(), facts);
    }
}

/// The durability the crate's docs claim: the SQLite this crate links commits with
/// `synchronous = FULL` (2) in WAL mode; the store never lowers it.
#[test]
fn commits_are_synced_in_full() {
    let (_dir, path) = store_path();
    SqliteStore::open(&path).unwrap().close().unwrap();
    let conn = Connection::open(&path).unwrap();
    let mode: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    let synchronous: i32 = conn
        .pragma_query_value(None, "synchronous", |row| row.get(0))
        .unwrap();
    assert_eq!((mode.as_str(), synchronous), ("wal", 2));
}

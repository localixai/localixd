//! The store adapter, layer 2 (AGENTS.md R3): `localixd_contracts::store::Store` over SQLite in
//! the store's format (`STORE_VERSION` 5, the tables `sessions` and `harness_facts`, WAL;
//! `tests/fixtures/README.md`), so the daemon opens a machine's `daemon.db` and keeps every
//! session id clients hold.
//! Files 0600 with their `-wal` and `-shm` (S4); a file of another version refused, never
//! migrated; a damaged entry read as nothing known.
//!
//! Synchronous by design: one owner holds the connection (P2) and the shell runs each call off
//! the async threads (async-spawn-blocking). Every write is one SQLite transaction, so a crash
//! between its statements leaves the old state or the new one, never a mix (`tests/store/crash.rs`
//! kills a writer at random moments and checks it). Durability: WAL with SQLite's default
//! `synchronous = FULL` (the WAL synced at every commit; on macOS a plain `fsync`, without
//! `F_FULLFSYNC`), so a write that returned survives the process's crash and, as far as the disk
//! keeps its word, a power cut.

mod error;
mod facts;
mod file;
mod id;
mod port;
mod schema;
mod sessions;

use std::path::Path;

use rusqlite::Connection;

pub use error::Error;
pub use schema::STORE_VERSION;

/// The daemon's state on the machine: one SQLite file under the daemon's home (or memory, in
/// tests). Our session ids are random (UUID v4) and never
/// reveal the harness or its id.
#[derive(Debug)]
pub struct SqliteStore {
    conn: Connection,
}

impl SqliteStore {
    /// Opens the store at `path`, making it (mode 0600) and its tables when it is new.
    ///
    /// # Errors
    /// [`Error::Version`] for a file of another format, untouched; [`Error::Private`] when its
    /// mode cannot be set; [`Error::Sqlite`] when SQLite cannot open or prepare it.
    pub fn open(path: &Path) -> Result<Self, Error> {
        file::create_private(path)?;
        let conn = Connection::open(path).map_err(Error::sqlite("open"))?;
        let store = Self::prepared(conn, path)?;
        file::keep_private(path)?;
        Ok(store)
    }

    /// A store that lives in memory only, for tests and for a daemon with no home.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite cannot make it.
    pub fn open_in_memory() -> Result<Self, Error> {
        let conn = Connection::open_in_memory().map_err(Error::sqlite("open"))?;
        Self::prepared(conn, Path::new(":memory:"))
    }

    fn prepared(mut conn: Connection, path: &Path) -> Result<Self, Error> {
        schema::prepare(&mut conn, path)?;
        // WAL, set after preparing, so a refused file is never changed.
        conn.pragma_update_and_check(None, "journal_mode", "wal", |_row| Ok(()))
            .map_err(Error::sqlite("set the journal mode"))?;
        Ok(Self { conn })
    }

    /// Closes the file, checkpointing its WAL, and says whether SQLite could.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses to close it (the connection is dropped all the same).
    pub fn close(self) -> Result<(), Error> {
        self.conn.close().map_err(|(_conn, source)| Error::Sqlite {
            op: "close",
            source,
        })
    }
}

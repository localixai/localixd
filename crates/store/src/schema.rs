//! The file's format, a contract of its own (`tests/fixtures/README.md`): the two tables below,
//! byte for byte, and [`STORE_VERSION`] in `pragma user_version`, so every build opens a file any
//! build of the same version wrote. A change to the format raises [`STORE_VERSION`]; there are no
//! migrations: a file of another version is refused and the person moves it away.

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::Error;

/// The format this daemon writes and reads, kept in `pragma user_version`.
pub const STORE_VERSION: u32 = 5;

/// The tables, then the version, made in one transaction: a crash or a failure part way leaves
/// an empty file, never tables without a version (which no later open could prepare).
const SCHEMA: &str = "
  create table sessions (
    id text primary key,
    harness text not null,
    harness_session text not null,
    cwd text not null,
    -- A title the person gave it; a harness's own never overwrites it.
    title text,
    -- 1 once its harness keeps it (a turn, or the harness listed it), else 0.
    kept integer not null,
    unique (harness, harness_session)
  );
  create table harness_facts (
    harness text primary key,
    facts text not null
  );
  pragma user_version = 5;
";

/// Makes an empty file's tables; refuses a file of another format, leaving it as it was.
pub(crate) fn prepare(conn: &mut Connection, path: &Path) -> Result<(), Error> {
    if current(version(conn)?) {
        return Ok(());
    }
    // Immediate: the version is read again under the write lock, so two daemons opening one new
    // file make its tables once.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(Error::sqlite("begin making the tables"))?;
    let found = version(&tx)?;
    if current(found) {
        return Ok(());
    }
    if found != 0 {
        return Err(Error::Version {
            path: path.to_path_buf(),
            found,
            expected: STORE_VERSION,
        });
    }
    tx.execute_batch(SCHEMA)
        .map_err(Error::sqlite("make the tables"))?;
    tx.commit().map_err(Error::sqlite("commit the tables"))
}

fn version(conn: &Connection) -> Result<i32, Error> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(Error::sqlite("read the store version"))
}

/// Whether SQLite's signed version is this daemon's.
fn current(found: i32) -> bool {
    u32::try_from(found).is_ok_and(|found| found == STORE_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_writes_the_version_it_is_read_with() {
        let mut conn = Connection::open_in_memory().unwrap();
        prepare(&mut conn, Path::new(":memory:")).unwrap();
        assert!(current(version(&conn).unwrap()));
        assert!(SCHEMA.contains(&format!("pragma user_version = {STORE_VERSION};")));
    }

    #[test]
    fn a_prepared_file_is_prepared_again_without_change() {
        let mut conn = Connection::open_in_memory().unwrap();
        prepare(&mut conn, Path::new(":memory:")).unwrap();
        prepare(&mut conn, Path::new(":memory:")).unwrap();
        assert!(current(version(&conn).unwrap()));
    }
}

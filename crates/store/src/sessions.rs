//! The `sessions` table: which harness session each of our ids stands for, whether the harness
//! keeps it yet, and the title the person gave it. Every statement is prepared once and cached on the connection; every write is
//! one transaction.

use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::{SessionKey, SessionRecord};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::{Error, SqliteStore, id};

const BY_PAIR: &str = "select id from sessions where harness = ?1 and harness_session = ?2";
const RECORD_BY_PAIR: &str =
    "select id, cwd, title, kept from sessions where harness = ?1 and harness_session = ?2";
const BY_ID: &str = "select harness, harness_session, cwd, title, kept from sessions where id = ?1";
const INSERT: &str =
    "insert into sessions (id, harness, harness_session, cwd, kept) values (?1, ?2, ?3, ?4, ?5)";
const RANDOM: &str = "select randomblob(16)";
const REBIND: &str =
    "update sessions set harness = ?1, harness_session = ?2, kept = 0 where id = ?3";
const KEEP: &str = "update sessions set kept = 1 where id = ?1";
const RENAME: &str = "update sessions set title = ?1 where id = ?2";
const REMOVE: &str = "delete from sessions where id = ?1";

impl SqliteStore {
    /// Our id for a harness session, made on first sight (not kept by its harness yet) and stable
    /// after.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the read or the write.
    pub fn id_for(
        &mut self,
        harness: &HarnessId,
        harness_session: &str,
        cwd: &str,
    ) -> Result<SessionId, Error> {
        // The common case, a session seen before, is one cached read and no write lock.
        if let Some(record) = by_pair(&self.conn, harness, harness_session)? {
            return Ok(record.id);
        }
        let tx = begin(&mut self.conn)?;
        let record = found_or_made(&tx, (harness, harness_session, cwd), false)?;
        tx.commit().map_err(Error::sqlite("commit an id"))?;
        Ok(record.id)
    }

    /// The record of each key, in their order, our id made on first sight for each, kept (the
    /// harness listed it; a key repeated gets one id). The ids one call makes are kept in one transaction, so a list page
    /// of new sessions waits on one commit and one sync, not one per session; they are durable
    /// when the call returns, before any client is told them, and a call that fails or is cut
    /// short keeps none of them.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses a read or the write.
    pub fn records(&mut self, keys: &[SessionKey]) -> Result<Vec<SessionRecord>, Error> {
        // The common case, a page seen before, is cached reads and no write lock.
        if let Some(records) = all_seen(&self.conn, keys)? {
            return Ok(records);
        }
        let tx = begin(&mut self.conn)?;
        let mut records = Vec::with_capacity(keys.len());
        for key in keys {
            let key = (&key.harness, key.harness_session.as_str(), key.cwd.as_str());
            records.push(found_or_made(&tx, key, true)?);
        }
        tx.commit().map_err(Error::sqlite("commit the ids"))?;
        Ok(records)
    }

    /// Our id for a harness session already seen, without making one.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the read.
    pub fn find(
        &self,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<Option<SessionId>, Error> {
        pair(&self.conn, harness, harness_session)
    }

    /// The record of one of our ids. A row whose harness is not a harness id (a file damaged by
    /// hand) reads as nothing known (S4).
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the read.
    pub fn get(&self, id: &SessionId) -> Result<Option<SessionRecord>, Error> {
        let row = self
            .conn
            .prepare_cached(BY_ID)
            .and_then(|mut by_id| {
                by_id
                    .query_row([id.as_str()], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    })
                    .optional()
            })
            .map_err(Error::sqlite("read a session"))?;
        Ok(
            row.and_then(|(harness, harness_session, cwd, title, kept): Row| {
                Some(SessionRecord {
                    id: id.clone(),
                    harness: HarnessId::try_from(harness).ok()?,
                    harness_session,
                    cwd,
                    title,
                    kept,
                })
            }),
        )
    }

    /// Points our id at another harness session, not kept by its harness yet (a move before the
    /// first prompt, or a session with no turn made anew). An id not known is left alone.
    ///
    /// # Errors
    /// [`Error::Taken`] when another of our ids stands for that harness session;
    /// [`Error::Sqlite`] when SQLite refuses the write.
    pub fn rebind(
        &mut self,
        id: &SessionId,
        harness: &HarnessId,
        harness_session: &str,
    ) -> Result<(), Error> {
        let changed = self.conn.prepare_cached(REBIND).and_then(|mut rebind| {
            rebind.execute(params![harness.as_str(), harness_session, id.as_str()])
        });
        match changed {
            Ok(_rows) => Ok(()),
            Err(source) if source.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
                Err(Error::Taken)
            }
            Err(source) => Err(Error::Sqlite {
                op: "rebind a session",
                source,
            }),
        }
    }

    /// Marks one of our ids as kept by its harness (its first turn). An id not known is left
    /// alone.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the write.
    pub fn keep(&mut self, id: &SessionId) -> Result<(), Error> {
        self.write(KEEP, "keep a session", params![id.as_str()])
    }

    /// Forgets one of our ids; its harness session gets a new id if it is seen again.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the write.
    pub fn remove(&mut self, id: &SessionId) -> Result<(), Error> {
        self.write(REMOVE, "remove a session", params![id.as_str()])
    }

    /// Keeps the title the person gave a session, over any the harness gives.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the write.
    pub fn rename(&mut self, id: &SessionId, title: &str) -> Result<(), Error> {
        self.write(RENAME, "rename a session", params![title, id.as_str()])
    }

    /// One statement, one transaction (autocommit).
    fn write(
        &self,
        sql: &'static str,
        op: &'static str,
        params: impl rusqlite::Params,
    ) -> Result<(), Error> {
        self.conn
            .prepare_cached(sql)
            .and_then(|mut statement| statement.execute(params))
            .map(|_rows| ())
            .map_err(Error::sqlite(op))
    }
}

/// A row of `sessions` as stored: harness, harness session, folder, title, kept.
type Row = (String, String, String, Option<String>, bool);

fn pair(
    conn: &Connection,
    harness: &HarnessId,
    harness_session: &str,
) -> Result<Option<SessionId>, Error> {
    conn.prepare_cached(BY_PAIR)
        .and_then(|mut by_pair| {
            by_pair
                .query_row([harness.as_str(), harness_session], |row| row.get(0))
                .optional()
        })
        .map(|id| id.map(SessionId::new))
        .map_err(Error::sqlite("find a session"))
}

/// The write lock taken up front (`begin immediate`), so the reads made under it stay true until
/// the commit, whatever another connection does.
fn begin(conn: &mut Connection) -> Result<Transaction<'_>, Error> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(Error::sqlite("begin making an id"))
}

/// Every key's record when all of them are seen already; none when one is not.
fn all_seen(conn: &Connection, keys: &[SessionKey]) -> Result<Option<Vec<SessionRecord>>, Error> {
    let mut records = Vec::with_capacity(keys.len());
    for key in keys {
        let Some(record) = by_pair(conn, &key.harness, &key.harness_session)? else {
            return Ok(None);
        };
        records.push(record);
    }
    Ok(Some(records))
}

/// The record of a harness session under the write lock: the one stored, read again as another
/// connection may have made it since, or a new id drawn and inserted, `kept` as said.
fn found_or_made(
    tx: &Transaction<'_>,
    (harness, harness_session, cwd): (&HarnessId, &str, &str),
    kept: bool,
) -> Result<SessionRecord, Error> {
    if let Some(record) = by_pair(tx, harness, harness_session)? {
        return Ok(record);
    }
    let random: [u8; 16] = tx
        .prepare_cached(RANDOM)
        .and_then(|mut random| random.query_row([], |row| row.get(0)))
        .map_err(Error::sqlite("draw an id"))?;
    let id = id::uuid_v4(random);
    tx.prepare_cached(INSERT)
        .and_then(|mut insert| {
            insert.execute(params![id, harness.as_str(), harness_session, cwd, kept])
        })
        .map_err(Error::sqlite("keep an id"))?;
    Ok(SessionRecord {
        id: SessionId::new(id),
        harness: harness.clone(),
        harness_session: harness_session.to_owned(),
        cwd: cwd.to_owned(),
        title: None,
        kept,
    })
}

/// The record of a harness session kept before, read by its pair.
fn by_pair(
    conn: &Connection,
    harness: &HarnessId,
    harness_session: &str,
) -> Result<Option<SessionRecord>, Error> {
    conn.prepare_cached(RECORD_BY_PAIR)
        .and_then(|mut by_pair| {
            by_pair
                .query_row([harness.as_str(), harness_session], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()
        })
        .map(|row| {
            row.map(|(id, cwd, title, kept)| SessionRecord {
                id: SessionId::new(id),
                harness: harness.clone(),
                harness_session: harness_session.to_owned(),
                cwd,
                title,
                kept,
            })
        })
        .map_err(Error::sqlite("find a session"))
}

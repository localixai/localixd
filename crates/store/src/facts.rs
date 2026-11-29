//! The `harness_facts` table: what the daemon last learned about each harness (its options, the
//! version they were learned at, its slash commands, its sign-in methods), so a picker lists a
//! harness's models and its commands without that harness running. Kept as a JSON object, the format's; the shape is the caller's
//! type `F` (the port's facts type, `contracts`), so this adapter knows storage only.
//!
//! A save merges what changed over what was kept, key by key at the top level, the change's keys
//! over the kept ones: `F` leaves out what it does not know
//! (`skip_serializing_if`), so a change names only the keys it sets. The file is the owner's alone
//! (S4), so a row that is not such an object is no attack: it reads as nothing known, and the
//! harness reports its facts again on its next start.

use localixd_contracts::ids::HarnessId;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{Error, SqliteStore};

const READ: &str = "select facts from harness_facts where harness = ?1";
const SAVE: &str = "insert into harness_facts (harness, facts) values (?1, ?2) \
                    on conflict (harness) do update set facts = excluded.facts";

impl SqliteStore {
    /// A harness's last facts; nothing known (`F::default()`) when none were kept or the row is
    /// damaged.
    ///
    /// # Errors
    /// [`Error::Sqlite`] when SQLite refuses the read.
    pub fn facts<F: DeserializeOwned + Default>(&self, harness: &HarnessId) -> Result<F, Error> {
        Ok(kept::<F>(&self.conn, harness)?.map_or_else(F::default, |(_object, facts)| facts))
    }

    /// Merges `change` over the harness's kept facts, in one transaction.
    ///
    /// # Errors
    /// [`Error::Facts`] or [`Error::FactsShape`] when `change` is not a JSON object;
    /// [`Error::Sqlite`] when SQLite refuses the read or the write.
    pub fn save_facts<F: Serialize + DeserializeOwned>(
        &mut self,
        harness: &HarnessId,
        change: &F,
    ) -> Result<(), Error> {
        let Value::Object(change) = serde_json::to_value(change).map_err(Error::Facts)? else {
            return Err(Error::FactsShape);
        };
        // Immediate: the read and the write hold one lock, so no other save lands between them.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Error::sqlite("begin saving facts"))?;
        let mut merged = kept::<F>(&tx, harness)?.map_or_else(Map::new, |(object, _facts)| object);
        merged.extend(change);
        let text = serde_json::to_string(&merged).map_err(Error::Facts)?;
        tx.prepare_cached(SAVE)
            .and_then(|mut save| save.execute(params![harness.as_str(), text]))
            .map_err(Error::sqlite("save facts"))?;
        tx.commit().map_err(Error::sqlite("commit facts"))
    }
}

/// A kept row: the JSON object as stored, and what `F` reads in it.
type Kept<F> = Option<(Map<String, Value>, F)>;

/// The kept row as its JSON object and as `F`, or nothing when there is none or it is damaged:
/// not JSON, not an object, or not an `F`.
fn kept<F: DeserializeOwned>(conn: &Connection, harness: &HarnessId) -> Result<Kept<F>, Error> {
    let text: Option<String> = conn
        .prepare_cached(READ)
        .and_then(|mut read| {
            read.query_row([harness.as_str()], |row| row.get(0))
                .optional()
        })
        .map_err(Error::sqlite("read facts"))?;
    Ok(text.and_then(|text| read(&text)))
}

/// Keys the stored object has and `F` does not know stay in it, so no save drops them.
fn read<F: DeserializeOwned>(text: &str) -> Kept<F> {
    let value = serde_json::from_str::<Value>(text).ok()?;
    // An object only: a struct would also read from a JSON array, field by position.
    let Value::Object(_) = &value else {
        return None;
    };
    let facts = F::deserialize(&value).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    Some((object, facts))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    struct Facts {
        a: Option<u8>,
    }

    #[test]
    fn reads_only_an_object_of_the_callers_shape() {
        assert_eq!(
            read::<Facts>(r#"{"a":1}"#).map(|(_, f)| f),
            Some(Facts { a: Some(1) })
        );
        for damaged in ["", "{", "[1]", "1", "null", r#"{"a":"x"}"#, r#"{"a":300}"#] {
            assert!(read::<Facts>(damaged).is_none(), "{damaged}");
        }
    }

    #[test]
    fn keeps_the_keys_the_caller_does_not_know() {
        let (object, _facts) = read::<Facts>(r#"{"a":1,"later":true}"#).unwrap();
        assert_eq!(object.get("later"), Some(&Value::Bool(true)));
    }
}

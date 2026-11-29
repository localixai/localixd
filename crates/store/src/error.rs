//! What the store fails with, typed and carrying its cause (err-thiserror-lib, err-source-chain).

use std::path::PathBuf;

/// A failure of the SQLite store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file has another format; there are no migrations before launch, so the person moves it
    /// away.
    #[error(
        "{} has store version {found}; this daemon reads version {expected} only. \
         Move the file away (or the whole daemon folder) and start again",
        path.display()
    )]
    Version {
        /// The file.
        path: PathBuf,
        /// The version in the file (`pragma user_version`, a signed 32-bit number).
        found: i32,
        /// The version this daemon reads and writes.
        expected: u32,
    },
    /// The file or one of its WAL files could not be made readable by the person alone (S4).
    #[error("cannot make {} readable by its owner alone", path.display())]
    Private {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// A session was to point at a harness session another of our sessions stands for.
    #[error("that harness session is already another session's")]
    Taken,
    /// A harness's facts could not be written as JSON.
    #[error("a harness's facts could not be written as JSON")]
    Facts(#[source] serde_json::Error),
    /// A harness's facts were written as JSON other than an object, which the file cannot keep.
    #[error("a harness's facts are not a JSON object")]
    FactsShape,
    /// SQLite refused an operation.
    #[error("sqlite refused to {op}")]
    Sqlite {
        /// What was being done, for the reader of the log.
        op: &'static str,
        /// SQLite's answer.
        #[source]
        source: rusqlite::Error,
    },
}

impl Error {
    /// A `map_err` for an operation SQLite may refuse.
    pub(crate) fn sqlite(op: &'static str) -> impl Fn(rusqlite::Error) -> Self {
        move |source| Self::Sqlite { op, source }
    }
}

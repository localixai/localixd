//! The HTTPS adapter, layer 2 (AGENTS.md R3): the ACP registry, its icons and the builds
//! `localixd harness add` downloads, and `POST /daemon/pair` (`post.rs`). `https://` only, or
//! `http://` to this machine; every redirect hop held to that and never away from https
//! ([`Address`]); every body capped as it arrives, so a larger one is cut off rather than held;
//! every request one deadline. A build is downloaded only against a pinned digest ([`Pinned`]),
//! hashed as it streams into its file, and a file whose digest is not the pinned one is removed
//! before the call returns: a wrong download leaves nothing.
//!
//! ureq is blocking; each request runs on tokio's blocking pool (async-spawn-blocking).

mod address;
mod fetch;
mod post;

pub use address::{Address, REDIRECTS_MAX};
pub use fetch::{Client, Pinned, Seen};

use std::path::PathBuf;

/// Why a fetch failed. Each names the address, for the person to read.
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// Not an address that may be fetched.
    #[error("{0} is not an address that can be fetched (https:)")]
    NotFetchable(String),
    /// A redirect left https.
    #[error("{0} redirected away from https")]
    LeftHttps(String),
    /// More redirects than [`REDIRECTS_MAX`].
    #[error("{0} redirected more than {REDIRECTS_MAX} times")]
    Redirects(String),
    /// It answered with a status that is not success.
    #[error("{url} answered {status}")]
    Status {
        /// The address.
        url: String,
        /// The status.
        status: u16,
    },
    /// Its body is larger than the cap, declared or as it came.
    #[error("{url} is larger than {}", size_text(*.limit))]
    TooLarge {
        /// The address.
        url: String,
        /// The cap.
        limit: u64,
    },
    /// The bytes downloaded are not the build the registry pinned.
    #[error("{url}: its {algorithm} is {actual}, the registry says {expected}")]
    Digest {
        /// The address.
        url: String,
        /// The digest's algorithm: `SHA-256` or `SHA-512`.
        algorithm: &'static str,
        /// What came.
        actual: String,
        /// What was pinned.
        expected: String,
    },
    /// The connection, TLS or the deadline failed.
    #[error("{url}: {source}")]
    Transport {
        /// The address.
        url: String,
        /// What failed.
        #[source]
        source: Box<ureq::Error>,
    },
    /// The body stopped coming (the connection closed early, the deadline passed).
    #[error("{url}: {source}")]
    Body {
        /// The address.
        url: String,
        /// What the read said.
        #[source]
        source: std::io::Error,
    },
    /// The download could not be written.
    #[error("{}: {source}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// The blocking thread of the request stopped first.
    #[error("the request stopped: {0}")]
    Stopped(#[from] tokio::task::JoinError),
}

impl PartialEq for HttpError {
    /// Two errors are the same when they say the same (tests compare refusals).
    fn eq(&self, other: &Self) -> bool {
        self.to_string() == other.to_string()
    }
}

/// A cap as the person reads it: whole MiB from 1 MiB, else KiB.
fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{} MiB", bytes.saturating_add(MIB / 2) / MIB)
    } else {
        let kib = f64::from(u32::try_from(bytes).unwrap_or(u32::MAX)) / 1024.0;
        format!("{kib} KiB")
    }
}

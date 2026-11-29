//! `localixd-files`'s tests: the cases of the sans-IO half, each module's doc naming what it
//! holds, and properties of each machine against a simple model of it (V1), seeded so a failure
//! repeats.
//!
//! The cases that need the machine (a real watch, a real tree with links, git's real output)
//! are `localixd-fs`'s (`crates/fs/tests/`), driving this crate's machines as the shell does.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed assertion is the test's failure"
)]

mod bounded;
mod drive;
mod entries;
mod listings;
mod paths;
mod rank;
mod read;
mod seeds;
mod tail;
mod watch;
mod watch_model;

use proptest::test_runner::{Config, RngSeed};

/// The seed every property starts from, so a failure repeats.
pub(crate) const SEED: u64 = 20_261_128;

/// A proptest configuration of `cases` runs from [`SEED`].
#[must_use]
pub(crate) fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    }
}

//! The store's evidence, one test binary:
//!
//! - `port`: the whole port this adapter serves, as `contracts` is to define it (today
//!   `contracts` names two of its calls), and the facts type it carries;
//! - `fake`: an in-memory store over `BTreeMap`s, the model;
//! - `contract`: the port's contract suite, run on the fake, on SQLite in memory and on disk;
//! - `model`: proptest: any sequence of calls gives the SQLite store's answers and the model's;
//! - `batch`: proptest: a page's `records` gives the ids `id_for` gives one key at a time;
//! - `disk`: the file's mode, version, persistence and refusals;
//! - `recorded_format`: a `daemon.db` in the recorded format opens here with every id and fact;
//! - `crash`: a writer killed at random moments leaves the state after some whole call (a page's
//!   `records` among them: all of its ids or none).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::unwrap_in_result,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]

mod batch;
mod contract;
mod crash;
mod disk;
mod fake;
mod model;
mod port;
mod recorded_format;

//! The configuration's evidence, one test binary:
//!
//! - `harnesses`, `sources`, `icon`, `resolve`, `access`, `grants`, `daemon`, `json`: the cases
//!   that hold the files' text and values, each named by what it shows;
//! - `listen`: where `serve` listens, decided from its flags and `[listen]`, protected mode, and
//!   the allow list against a model of an address block (V1);
//! - `recorded`: answers recorded on a set of files (`fixtures/`), replayed against this crate;
//! - `entries`: a whole `[[harness]]` entry added and removed as a client asks, and what
//!   `harnesses/remove` takes away;
//! - `properties`, `edits`: proptest over generated files (unknown keys refused, round trips, the
//!   merge's laws, edits that leave every untouched byte);
//! - `seeds`: the fuzz targets' properties over their corpora and over random text (V5).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::unwrap_in_result,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]

mod access;
mod daemon;
mod edits;
mod entries;
mod fuzzing;
mod grants;
mod harnesses;
mod icon;
mod json;
mod listen;
mod properties;
mod recorded;
mod replay;
mod resolve;
mod seeds;
mod sources;
mod support;

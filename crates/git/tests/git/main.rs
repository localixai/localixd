//! The git crate's evidence, one test binary:
//!
//! - `repository`, `changes`, `hiding`: every operation against real repositories, driven over
//!   the person's own git (`support`);
//! - `porcelain`: V1, the parsers against a model of what git writes, and any bytes;
//! - `plans`: what every operation asks git, whatever git answers (S3), and the batches;
//! - `fuzz_seeds`: the fuzz targets' seeds, held to each target's property on stable (V5).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_in_result,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]

mod changes;
mod fuzz_seeds;
mod hiding;
mod plans;
mod porcelain;
mod repository;
mod support;

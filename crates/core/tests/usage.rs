//! The usage board through the whole core, a harness saying its usage in `_meta` (`usage/rig.rs`):
//!
//! - `daemon`: the harnesses' usage as a client sees it, and the cut that still holds (D4);
//! - `board`: a window's reset, one due moment while someone watches (E5);
//! - `limits`: a window read from `_meta` by any rules, against a model (V1);
//! - `props`: the board against a model: every call answered once, each device its own
//!   harnesses, each watcher told once per change (V1).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "usage/board.rs"]
mod board;
#[path = "usage/daemon.rs"]
mod daemon;
#[path = "usage/limits.rs"]
mod limits;
#[path = "usage/props.rs"]
mod props;
#[path = "usage/rig.rs"]
mod rig;

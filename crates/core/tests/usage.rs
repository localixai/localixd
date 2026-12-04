//! The usage board through the whole core, a harness saying its usage in `_meta` (`usage/rig.rs`):
//!
//! - `daemon`: the harnesses' usage as a client sees it, and the cut that still holds (D4);
//! - `board`: a window's reset, one due moment while someone watches (E5);
//! - `limits`: a window read from `_meta` by any rules, against a model (V1);
//! - `each`: many windows read from one word keyed by name, against a model (V1);
//! - `asked`: a harness's program asked on a refresh or a stale list, once at a time (E5);
//! - `kept`: the windows kept in the harness's facts and on the board after a restart;
//! - `props`: the board against a model: every call answered once, each device its own
//!   harnesses, each watcher told once per change (V1).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    reason = "test code: a broken expectation is the test's failure"
)]

#[path = "usage/asked.rs"]
mod asked;
#[path = "usage/board.rs"]
mod board;
#[path = "usage/daemon.rs"]
mod daemon;
#[path = "usage/each.rs"]
mod each;
#[path = "usage/kept.rs"]
mod kept;
#[path = "usage/limits.rs"]
mod limits;
#[path = "usage/props.rs"]
mod props;
#[path = "usage/rig.rs"]
mod rig;

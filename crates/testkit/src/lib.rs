//! Tests' tools, never a dependency of working code (AGENTS.md R5): the deterministic simulation
//! of the core (V2) and the fakes it runs against.
//!
//! - [`Rng`]: one seeded sequence of choices; a seed replays a run exactly.
//! - [`FakeWorld`]: what the shell's adapters would do with each [`Effect`](localixd_core::Effect)
//!   (a harness that starts and answers, a store that numbers sessions), its outcomes held back
//!   as inputs still to come, delivered in an order the seed picks: the interleavings.
//! - [`Client`] and [`Op`]: what clients do, as frames; [`Log`]: what clients were answered,
//!   with the invariants every run must keep ([`Log::check`]).
//! - [`simulate`]: a seeded run of the core alone on a fake clock, from boot to exit.
//! - [`agent`]: the scripted fake ACP v2 agent and the misbehaving one, run by the daemon as
//!   harness processes (the binaries `fake-agent` and `fault-agent`).

pub mod agent;
mod boot;
mod fake;
mod fake_agent;
mod fake_machine;
mod fake_store;
mod log;
mod rng;
mod sim;

pub use boot::{WALL_MS, boot};
pub use fake::FakeWorld;
pub use fake_agent::{FakeSession, FakeSessions};
pub use log::Log;
pub use rng::Rng;
pub use sim::{Client, Op, Run, simulate};

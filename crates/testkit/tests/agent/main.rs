//! The fake agent run as its process (`fake-agent`), driven by a client with every message it
//! sends checked against the official ACP v2 schema: the TypeScript test kit's
//! `fake-agent.test.ts` (`turn`) and `fake-agent-sessions.test.ts` (`sessions`), ported. Where
//! the TypeScript tests reach into the fake in process, these use its environment: a store file
//! shared by two runs, `FAKE_AGENT_*` for its quirks, SIGUSR1 for a stalled replay.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unnecessary_wraps,
    reason = "test code: a broken fixture is the test's failure; a client's answers are `Option`s by \
              their type, `None` never answering"
)]

mod client;
mod seen;
mod sessions;
mod turn;
mod v1;

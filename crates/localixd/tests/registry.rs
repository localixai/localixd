//! The registry's I/O in the shell (V2, against real files and a server on this machine): builds
//! installed and refused, `harness add` and `remove` of builds and npm packages, detection at the
//! start, a client making the same changes over ACP, and one adding an agent by its command.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "registry/add.rs"]
mod add;
#[path = "registry/client.rs"]
mod client;
#[path = "registry/defined.rs"]
mod defined;
#[path = "registry/detect.rs"]
mod detect;
#[path = "registry/install.rs"]
mod install;
#[path = "registry/npm.rs"]
mod npm;
#[path = "registry/npm_refused.rs"]
mod npm_refused;
#[path = "registry/refused.rs"]
mod refused;
#[path = "registry/server.rs"]
mod server;
#[path = "registry/tar.rs"]
mod tar;
#[path = "registry/warm.rs"]
mod warm;

//! A harness of the driven daemon made to fail: how it fails, and what it answers then in place
//! of the fake's own answer (map LXD-002).

use localixd_contracts::acp::Error;
use localixd_contracts::frame::{Inbound, ToHarness};
use localixd_contracts::ids::HarnessId;
use localixd_core::{HarnessConn, Input};
use serde_json::json;

use crate::driver::Daemon;

/// How a harness fails, when it is made to.
#[derive(Debug, Clone)]
pub(crate) enum Fault {
    /// It answers `initialize` with this error code (`-32022`: it speaks another version).
    Initialize(i32),
    /// It answers `session/list` with this error.
    List(i32, &'static str),
    /// It answers `session/list` with something that is not a page of sessions.
    Page,
}

impl Daemon {
    /// What a harness made to fail answers `frame`, if its fault touches it.
    pub(crate) fn fault(
        &self,
        conn: HarnessConn,
        id: &HarnessId,
        frame: &ToHarness,
    ) -> Option<Input> {
        let (ask, result) = match (self.faults.get(id)?, frame) {
            (Fault::Initialize(code), ToHarness::Initialize { ask, .. }) => {
                (*ask, Err(Error::new(*code, "refused")))
            }
            (Fault::List(code, message), ToHarness::Request { ask, method, .. })
                if *method == "session/list" =>
            {
                (*ask, Err(Error::new(*code, *message)))
            }
            (Fault::Page, ToHarness::Request { ask, method, .. }) if *method == "session/list" => {
                (*ask, Ok(json!({ "sessions": "none" })))
            }
            _ => return None,
        };
        Some(Input::from_harness(conn, Inbound::Answer { ask, result }))
    }
}

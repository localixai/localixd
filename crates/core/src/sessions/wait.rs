//! What each of the sessions' requests waits for: the rest of it once a harness, the store or a
//! client answers (`replies.rs` says where each answer goes).

use localixd_contracts::ids::{HarnessId, SessionId};
use serde_json::Value;

use super::book::Bounds;
use super::folder::Then;
use super::live::Work;
use crate::ConnId;
use crate::machine::Caller;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Wait {
    /// The harness's answer to `session/new`; `initial` the client's initial option values,
    /// applied once it answers (`initial.rs`).
    Made {
        from: Caller,
        harness: HarnessId,
        cwd: String,
        mcp: Value,
        initial: Vec<Value>,
    },
    /// The harness's answer to one initial value set in a new session (`made` its answer to
    /// `session/new` so far), `rest` still to apply.
    Initial {
        making: Box<super::initial::Making>,
        made: Value,
        rest: Vec<Value>,
    },
    /// The store's id for the harness's new session.
    Stored {
        from: Caller,
        harness: HarnessId,
        harness_session: String,
        cwd: String,
        answer: Value,
        mcp: Value,
    },
    /// The store's record of a session to open, and what waits for it.
    Found { id: SessionId, work: Box<Work> },
    /// The harness's answer to `session/resume`.
    Resumed { id: SessionId, replay: bool },
    /// The harness's answer to `session/prompt`.
    Prompted {
        from: Caller,
        id: SessionId,
        key: String,
        keyed: bool,
        fresh: bool,
        prompt: Value,
    },
    /// The harness's answer to `session/close`; the client's close is answered with it.
    Closed { from: Option<Caller> },
    /// The harness's answer to `session/set_config_option`.
    Configured { from: Caller, id: SessionId },
    /// The new harness's answer to `session/new` for a session moving to it (`moves.rs`).
    Moved {
        from: Caller,
        id: SessionId,
        harness: HarnessId,
        model: Option<String>,
    },
    /// That harness's answer to `session/set_config_option` of the chosen model in its new session
    /// `theirs` (`made` its answer to `session/new`), before the session moves.
    MoveSet {
        from: Caller,
        id: SessionId,
        harness: HarnessId,
        theirs: String,
        made: Value,
    },
    /// The harness's answer to `session/new` for a session with no turn it no longer found
    /// (`remade.rs`).
    Remade {
        id: SessionId,
        harness: HarnessId,
        replay: bool,
    },
    /// Its answer to `session/set_config_option` of an option set again there; `made` the new
    /// session's answer so far, `resets` the options still to set.
    Reset {
        id: SessionId,
        replay: bool,
        made: Value,
        resets: Vec<super::remade::Reset>,
    },
    /// The store's record of a session to delete.
    Deleting { from: Caller, id: SessionId },
    /// The harness's answer to `session/delete`.
    Deleted {
        from: Caller,
        id: SessionId,
        harness: HarnessId,
        harness_session: String,
        cwd: String,
    },
    /// The harness's answer to what a client asked of one of its calls or terminals
    /// (`passed.rs`), passed back as it came.
    Passed { from: Caller },
    /// The harness's answer to `session/options` for a new session there (`options_of.rs`).
    Optioned {
        from: Caller,
        harness: HarnessId,
        cwd: String,
    },
    /// The harness's answer to `session/options` asked before any session (`learning.rs`).
    Learned { harness: HarnessId },
    /// The store's record of a session whose options a client asked (`options_of.rs`).
    OptionsOf { from: Caller, id: SessionId },
    /// The store wrote what the sessions told it; nothing waits.
    Written,
    /// The machine's read of a new or opened session's folder.
    Folder { from: Caller, then: Box<Then> },
    /// A client's answer to a question put to it.
    Answer { ask: u64, conn: ConnId },
    /// A client's answer to a question tied to a request made for it (`tied.rs`).
    Tied { number: u64 },
    /// A session file's print after a change of the daemon's own (`outside.rs`).
    Noted { id: SessionId, path: String },
    /// A session file's print after a change the watch could not name.
    Judged { id: SessionId, path: String },
    /// A session file's print at use: the opening `work` waits for it.
    Checked {
        id: SessionId,
        work: Box<Work>,
        tail: Option<Bounds>,
        path: String,
    },
}

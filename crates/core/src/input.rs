//! What the world hands the core (P1): every event, with the moment the shell passes beside it.
//! Closed at every level (pat-exhaustive-enum, type-no-stringly): a frame's method is parsed into
//! its family's call at the edge ([`Input::from_client`], [`Input::from_harness`]), so the core
//! never compares a method's text. A family (sessions, the index, access) adds its calls in its
//! own module's `Call` and `Note`, never here.

use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId};
use localixd_contracts::ids::SessionId;
use localixd_contracts::store::{HarnessFacts, SessionRecord};
use localixd_contracts::wire::Meta;
use serde_json::Value;

use crate::io::{GitAnswer, ReadAnswer, WatchEvent};
use crate::route::{Call, HarnessCall, HarnessNote, Note};
use crate::{ConnId, DeviceGrant, HarnessConn};

/// One event of the world, as the shell tells the core.
#[derive(Debug, PartialEq)]
pub enum Input {
    /// Something on a client's connection.
    Client(ConnId, ClientEvent),
    /// Something on a harness process's connection, or its end.
    Harness(HarnessConn, HarnessEvent),
    /// The store's answer to an [`Effect::Store`](crate::Effect::Store).
    Store(AskId, StoreAnswer),
    /// A bounded read's answer.
    Read(AskId, ReadAnswer),
    /// Git's answer.
    Git(AskId, GitAnswer),
    /// A watched folder changed (the session index's outside changes).
    Watch(WatchEvent),
    /// What each device may do now (`access.toml` changed): every device let in, with its grant.
    /// An open connection's grant is replaced; one whose device is not let in any more is closed,
    /// and refused as revoked until it is.
    Grants(Vec<DeviceGrant>),
    /// The moment [`Core::next_due`](crate::Core::next_due) named has come.
    Due,
    /// The daemon is ending (`acp --embedded`'s input closed, SIGTERM): every harness is stopped,
    /// then [`Effect::Exit`](crate::Effect::Exit).
    Shutdown,
    /// The daemon's program was replaced on disk (`serve` follows it): it ends as on
    /// [`Input::Shutdown`], but only once no session has a turn running, work beside one or a
    /// question waiting, so no turn is cut (D6). Until then it serves as before.
    Retire,
    /// The devices' keeper's answer to an [`Effect::Devices`](crate::Effect::Devices).
    Devices(AskId, crate::io::DevicesAnswer),
    /// The daemon started: the folders of its `PATH`, followed while a client listens (a command
    /// installed there checks the machine again), and a check of the machine now, which makes the
    /// harnesses ready (the shell's warm-up) whether or not a client listens.
    Started {
        /// The `PATH` folders, absolute, in order.
        path: Vec<String>,
    },
    /// Where the shell's warm-up stands: every step, whole. Kept for `_ai.localix/harnesses/list`
    /// and told to every client as `_ai.localix/harnesses/preparing`.
    Preparing(localixd_contracts::ext::harnesses::HarnessesPreparing),
}

impl Input {
    /// A client's frame as the core takes it: a request's method parsed into its call (a method no
    /// family serves, or params that do not parse, is the error it is answered with).
    #[must_use]
    pub fn from_client(conn: ConnId, frame: Inbound) -> Self {
        let event = match frame {
            Inbound::Request {
                req,
                method,
                params,
            } => ClientEvent::Request {
                req,
                call: Call::parse(&method, params),
            },
            Inbound::Notification { method, params } => {
                Note::parse(&method, params).map_or(ClientEvent::Ignored, ClientEvent::Notified)
            }
            Inbound::Answer { ask, result } => ClientEvent::Answered { ask, result },
            Inbound::Closed => ClientEvent::Closed,
        };
        Self::Client(conn, event)
    }

    /// A harness's frame as the core takes it, cut at the `_meta` boundary (D4) and parsed as
    /// [`Input::from_client`] does. What its update or answer said in its own `_meta` is read
    /// first, for usage alone ([`boundary::said`](crate::access::boundary::said)).
    #[must_use]
    pub fn from_harness(harness: HarnessConn, frame: Inbound) -> Self {
        let said = crate::access::boundary::said(&frame).map(Box::new);
        let event = match crate::access::boundary::from_harness(frame) {
            Inbound::Request {
                req,
                method,
                params,
            } => HarnessEvent::Request {
                req,
                call: HarnessCall::parse(&method, params),
            },
            Inbound::Notification { method, params } => {
                HarnessNote::parse(&method, params).map_or(HarnessEvent::Ignored, |note| {
                    HarnessEvent::Notified { note, said }
                })
            }
            Inbound::Answer { ask, result } => HarnessEvent::Answered { ask, result, said },
            Inbound::Closed => HarnessEvent::Closed,
        };
        Self::Harness(harness, event)
    }
}

/// Something on a client's connection.
#[derive(Debug, PartialEq)]
pub enum ClientEvent {
    /// The transport accepted it, for the device its credential names, with that device's grant.
    Opened(Box<DeviceGrant>),
    /// A request: its call, or the error it is answered with as it is.
    Request {
        /// The adapter's number for it.
        req: ReqId,
        /// What it asks.
        call: Result<Call, Error>,
    },
    /// A notification the core takes, or why its params did not parse (logged: a notification
    /// is never answered).
    Notified(Result<Note, Error>),
    /// A notification of a method no family takes: ignored, as JSON-RPC has it.
    Ignored,
    /// The client's answer to a request the core sent it.
    Answered {
        /// The core's number for the request.
        ask: AskId,
        /// The answer.
        result: Result<Value, Error>,
    },
    /// The connection closed.
    Closed,
}

/// Something on a harness's connection, or its process's end.
#[derive(Debug, PartialEq)]
pub enum HarnessEvent {
    /// A request of the harness (a permission, a file read).
    Request {
        /// The adapter's number for it.
        req: ReqId,
        /// What it asks.
        call: Result<HarnessCall, Error>,
    },
    /// A notification of the harness (`session/update`).
    Notified {
        /// What it says, or why its params did not parse.
        note: Result<HarnessNote, Error>,
        /// What its update said in its own `_meta`, as it came, for usage alone (D4).
        said: Option<Box<Meta>>,
    },
    /// A notification of a method no family takes: ignored.
    Ignored,
    /// The harness's answer to a request the core sent it.
    Answered {
        /// The core's number for the request.
        ask: AskId,
        /// The answer.
        result: Result<Value, Error>,
        /// What its result said in its own `_meta`, as it came, for usage alone (D4).
        said: Option<Box<Meta>>,
    },
    /// Its connection closed (its output ended); [`HarnessEvent::Ended`] follows.
    Closed,
    /// Its process ended, on its own or stopped.
    Ended(Ended),
}

/// How a harness process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// Its exit code, when it exited.
    pub code: Option<i32>,
    /// The signal that ended it, when one did.
    pub signal: Option<i32>,
    /// Whether the daemon stopped it.
    pub stopped: bool,
}

/// The store's answer, one per [`StoreCall`](crate::StoreCall) kind.
#[derive(Debug, Clone, PartialEq)]
pub enum StoreAnswer {
    /// The daemon's id for a harness session (`IdFor`).
    Id(SessionId),
    /// A session's record, if the id is known (`Get`).
    Record(Option<SessionRecord>),
    /// The id of a harness session seen before, if it was (`Find`).
    Found(Option<SessionId>),
    /// What is known of a harness (`Facts`).
    Facts(Box<HarnessFacts>),
    /// The write is done (`Rebind`, `Remove`, `Rename`, `SaveFacts`).
    Done,
    /// The store refused; what it said, for the log (S7: never what the call carried).
    Failed(String),
    /// Each session's record, in the order asked (`Records`).
    Records(Vec<SessionRecord>),
}

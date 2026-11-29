//! The machine's edge: its settings, the inputs the shell feeds it and the effects it asks of
//! the shell.

use std::time::Duration;

use crate::url::{LinkUrl, StreamId};

/// How long the link may hear nothing before it is dropped and dialled again (`LINK_SILENCE_MS`):
/// the service pings a link quiet for about 24 s, so a live one is never quiet past about 28 s;
/// 60 s lets one ping be late or lost and still finds a dead link within a minute.
pub const LINK_SILENCE: Duration = Duration::from_secs(60);

/// What the link is opened with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The service's link address.
    pub base: LinkUrl,
    /// Keep one stream dialled ahead (`<base>/spare`) while the link is up.
    pub spare: bool,
    /// The first wait before dialling again after a drop.
    pub retry_first: Duration,
    /// The longest wait the doubling reaches.
    pub retry_max: Duration,
    /// How long one dial (the report and the upgrade, or a stream's upgrade) may take.
    pub dial_timeout: Duration,
    /// How long the link may hear nothing ([`LINK_SILENCE`]).
    pub silence: Duration,
    /// Seeds the jitter of the redials, so a run replays exactly (V2).
    pub seed: u64,
}

impl Settings {
    /// The defaults: a spare, retries from 1 s doubling to 30 s, dials given up after 10 s,
    /// [`LINK_SILENCE`].
    #[must_use]
    pub fn new(base: LinkUrl, seed: u64) -> Self {
        Self {
            base,
            spare: true,
            retry_first: Duration::from_secs(1),
            retry_max: Duration::from_secs(30),
            dial_timeout: Duration::from_secs(10),
            silence: LINK_SILENCE,
            seed,
        }
    }
}

/// One dial of the link itself; events of an older dial are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DialId(pub(crate) u64);

impl DialId {
    /// The dial's number, counted from 1 in the order they were made.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One stream socket the link dialled, from its dial to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamKey(pub(crate) u64);

impl StreamKey {
    /// The stream's number, counted from 1 in the order they were dialled.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Who a stream is for: the client the service named, or the spare a client's first frame takes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// A stream the service asked for by id, at `<base>/<id>`.
    Id(StreamId),
    /// The spare, at `<base>/spare`.
    Spare,
}

/// Why a dial did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialFailure {
    /// The service answered the upgrade with this HTTP status instead of 101.
    Status(u16),
    /// Anything else, as the shell's socket said it.
    Said(String),
}

/// What happened on one dial of the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// The socket is open.
    Opened,
    /// The dial failed before it opened.
    Failed(DialFailure),
    /// A text frame from the service.
    Text(String),
    /// Anything else heard: a ping, a pong, a binary frame.
    Heard,
    /// The socket ended (a close, a FIN, an error), with why.
    Ended(String),
}

/// What happened on one stream socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// The socket is open.
    Opened,
    /// The dial failed before it opened.
    Failed(DialFailure),
    /// The first frame arrived (what takes a spare).
    FirstFrame,
    /// The socket is gone, from either end.
    Ended,
}

/// One event for the machine, with the moment it happened passed beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// On a dial of the link.
    Control(DialId, Control),
    /// On a stream.
    Stream(StreamKey, StreamEvent),
    /// The moment [`crate::Link::next_due`] named has come (or any later one).
    Due,
    /// The daemon stops the link: no more dials, everything closed.
    Stop,
}

/// What the machine asks the shell to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Read the machine report and dial the link at `url` with the bearer token.
    DialControl {
        /// Names this dial's events.
        dial: DialId,
        /// The link's address.
        url: String,
    },
    /// Terminate the link's socket at once, no close handshake (or abort its dial).
    DropControl(DialId),
    /// Dial a stream socket at `url` with the bearer token (no machine report).
    DialStream {
        /// Names this stream's events.
        key: StreamKey,
        /// `<base>/<id>` or `<base>/spare`.
        url: String,
        /// Who it is for.
        target: Target,
    },
    /// Close the stream with 1000, or abort its dial if it is still out.
    CloseStream(StreamKey),
    /// The stream is a client's from now on: start its responder.
    Adopt {
        /// The stream.
        key: StreamKey,
        /// Who it is for.
        target: Target,
    },
    /// Say how the link fares, for the log and the status file.
    Report(Report),
}

/// How the link fares, for the daemon's log; never a token or a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The link is open and watched.
    Up,
    /// The link dropped or did not open; dialled again after `retry_in`.
    Down {
        /// Why.
        reason: String,
        /// The wait before the next dial.
        retry_in: Duration,
    },
    /// A stream asked for, or the spare (`id` "spare"), could not be opened.
    Refused {
        /// The id, at most its first 32 characters.
        id: String,
        /// Why.
        reason: String,
    },
}

//! The link to a service, layer 1 and sans-IO (AGENTS.md R2): the relay protocol a service that
//! speaks the link protocol serves, as a state machine, sockets left to `localixd-transport`.
//!
//! What it decides: when to dial (at [`Link::start`] and after a drop), the backoff that
//! doubles to 30 s taken at random from its second half (the seed is an input, V2), the dial
//! given up after 10 s, the link dropped after 60 s heard nothing ([`LINK_SILENCE`]), the one
//! spare kept ahead and when not to dial it again, `{"open": "<id>"}` turned into a stream to
//! open, the machine report's header ([`report`]: `localix-machine`, base64url JSON, at most 8192
//! characters), and `link.status.json`'s state ([`status`]). Every wait is a due moment
//! ([`Link::next_due`], E5); the shell arms one timer for it and feeds [`Input::Due`].
//!
//! The wire is the link protocol's relay contract and changes only with it. What the shell owns:
//! when `[link]` or `link.token` changed (a new [`Link`]), reading the machine report for each
//! [`Effect::DialControl`], the bearer token, and each stream's frames once adopted.

mod backoff;
mod io;
mod machine;
pub mod report;
pub mod status;
mod streams;
mod url;

pub use io::{
    Control, DialFailure, DialId, Effect, Input, LINK_SILENCE, Report, Settings, StreamEvent,
    StreamKey, Target,
};
pub use machine::{Link, NO_ANSWER, REPORT_REFUSED};
pub use streams::SPARE_SEGMENT;
pub use url::{LinkUrl, LinkUrlError, StreamId, StreamIdError, open_request};

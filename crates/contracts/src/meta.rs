//! The daemon's protocol number and its `_meta` keys with the shape under each. Only the daemon
//! writes keys under `ai.localix/`; the boundary cuts them from what harnesses and clients send
//! (D4). The one key both sides write is [`PROTOCOL`], the extension's advertisement in each
//! side's `initialize` capabilities.

use serde::{Deserialize, Serialize};

use crate::access::DeviceGrant;
use crate::ext::harnesses::HarnessSummary;
use crate::ids::HarnessId;
use crate::stream::Cursor;
use crate::time::Timestamp;
use crate::wire::{Count, False, Meta, True, Whole, present};

/// Raised by any change a client must follow; a client and a daemon that say different numbers do
/// not work together.
pub const LOCALIX_PROTOCOL: u32 = 4;

/// What every method and notification of the extension is named with (`_ai.localix/...`).
pub const METHOD_PREFIX: &str = "_ai.localix/";

/// The extension's advertisement: the key under `capabilities._meta` of `initialize` (v1:
/// `agentCapabilities._meta` and `clientCapabilities._meta`), holding the [`LOCALIX_PROTOCOL`] the
/// side speaks. Both sides advertise under this one key, as ACP asks of an extension that spans
/// capability groups ("Use `capabilities._meta` for standalone extensions", "Both sides advertise
/// an extension under the same namespaced key", <https://agentclientprotocol.com/protocol/v2/draft/extensibility>;
/// v1: "Implementations SHOULD use the `_meta` field in capability objects to advertise support
/// for extensions and their methods", <https://agentclientprotocol.com/protocol/extensibility>).
/// The daemon sends a client the extension's notifications and requests only when that client
/// advertised it ("Implementations MUST NOT infer peer support from their own schema selection",
/// same v2 page); a client calls our methods whether or not it advertised.
pub const PROTOCOL: &str = "ai.localix/protocol";

/// The `initialize` result's key: the daemon's version, protocol, harnesses and the device's
/// grant. It stays on the result's own `_meta`, not under the capabilities: it is what the daemon
/// says of itself and this device, data rather than an advertisement of support.
pub const DAEMON: &str = "ai.localix/daemon";
/// The key of the harness a session runs in, or a `session/new` picks.
pub const HARNESS: &str = "ai.localix/harness";
/// A `session/update` notification's place in its session's stream: `<epoch>:<seq>`.
pub const CURSOR: &str = "ai.localix/cursor";
/// When the daemon first saw an update, in milliseconds since the Unix epoch.
pub const AT: &str = "ai.localix/at";

/// Every key of ours in `_meta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MetaKey {
    /// [`DaemonMeta`] on the `initialize` result.
    Daemon,
    /// [`ProtocolMeta`] under `capabilities._meta` of `initialize`, both ways ([`PROTOCOL`]).
    Protocol,
    /// [`HarnessMeta`] on a session, [`HarnessPick`] on `session/new` and `session/options`, on
    /// a sign-in call passed through to a harness and on the `auth/status_update` it says.
    Harness,
    /// [`SubagentMeta`] on an update made by or launching a subagent.
    Subagent,
    /// A [`Cursor`] on every update sent to a watcher, and `replay_complete`.
    Cursor,
    /// [`AtMeta`] on every numbered update.
    At,
    /// `false` ([`False`]) on a mode value under which the agent acts without asking.
    Approvals,
    /// [`TurnMeta`] on each `session/list` entry.
    Turn,
    /// [`PromptMeta`] on a `user_message` echoed live.
    Prompt,
    /// [`crate::stream::HistoryMeta`] on the `replay_complete` of a tail.
    History,
    /// [`PlaceMeta`] in every session update the daemon sends.
    Place,
    /// [`ListMeta`] on a `session/list` result.
    List,
    /// [`TerminalsMeta`] under a v1 client's `clientCapabilities._meta`.
    Terminals,
    /// [`StateMeta`] under a v1 client's `clientCapabilities._meta`.
    State,
}

impl MetaKey {
    /// Every key, in the contract's order (`META`).
    pub const ALL: [Self; 14] = [
        Self::Harness,
        Self::Daemon,
        Self::Protocol,
        Self::Subagent,
        Self::Cursor,
        Self::At,
        Self::Approvals,
        Self::Turn,
        Self::Prompt,
        Self::History,
        Self::Place,
        Self::List,
        Self::Terminals,
        Self::State,
    ];

    /// The key as `_meta` holds it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daemon => DAEMON,
            Self::Protocol => PROTOCOL,
            Self::Harness => HARNESS,
            Self::Subagent => "ai.localix/subagent",
            Self::Cursor => CURSOR,
            Self::At => AT,
            Self::Approvals => "ai.localix/approvals",
            Self::Turn => "ai.localix/turn",
            Self::Prompt => "ai.localix/prompt",
            Self::History => "ai.localix/history",
            Self::Place => "ai.localix/place",
            Self::List => "ai.localix/list",
            Self::Terminals => "ai.localix/terminals",
            Self::State => "ai.localix/state",
        }
    }
}

/// `ai.localix/daemon`'s `protocol`: a whole number from 1.
pub type ProtocolNumber = Whole<1, { crate::wire::MAX_SAFE }>;

/// `ai.localix/protocol` under `capabilities._meta`: the [`LOCALIX_PROTOCOL`] the side speaks.
pub type ProtocolMeta = ProtocolNumber;

/// The `_meta` of a capabilities object that advertises the extension: [`PROTOCOL`] with this
/// build's [`LOCALIX_PROTOCOL`]. The daemon's `initialize` answer carries it, and so does every
/// client of ours that takes the extension's notifications.
#[must_use]
pub fn advertisement() -> Meta {
    let mut meta = Meta::with_capacity(1);
    meta.insert(PROTOCOL.to_owned(), LOCALIX_PROTOCOL.into());
    meta
}

/// The protocol a peer's capabilities `_meta` advertises, if it does: [`PROTOCOL`] holding a
/// [`ProtocolMeta`]. Any other value under the key advertises nothing, so the peer is spoken to
/// in plain ACP. A number other than ours still advertises the extension: the peer reads the
/// daemon's number from its answer and decides whether the two work together.
#[must_use]
pub fn advertised(meta: Option<&Meta>) -> Option<ProtocolMeta> {
    let value = meta?.get(PROTOCOL)?;
    ProtocolMeta::deserialize(value).ok()
}

/// `ai.localix/daemon` on the `initialize` result: the daemon's version and protocol, every
/// harness, and what this connection's device was granted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DaemonMeta {
    /// The daemon's version.
    pub version: String,
    /// Its [`LOCALIX_PROTOCOL`].
    pub protocol: ProtocolNumber,
    /// Every harness.
    pub harnesses: Vec<HarnessSummary>,
    /// What this connection's device was granted.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub access: Option<DeviceGrant>,
}

/// `ai.localix/harness` on a session and each `session/list` entry: the harness it runs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessMeta {
    /// Its id.
    pub id: HarnessId,
    /// Its name, to show.
    pub name: String,
}

/// `ai.localix/harness` on `session/new` and `session/options` params: the harness asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessPick {
    /// Its id.
    pub id: HarnessId,
}

/// A session's turn as a list shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnState {
    /// No turn runs.
    Idle,
    /// A turn runs.
    Running,
    /// A turn runs and waits on the person: a permission, a question.
    Waiting,
}

/// `ai.localix/turn`: the turn's state and since when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TurnMeta {
    /// The state.
    pub state: TurnState,
    /// Since when.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub since: Option<Timestamp>,
}

/// `ai.localix/list` on a `session/list` result: where the list stood when it was read, and the
/// harnesses whose sessions are still being read for the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ListMeta {
    /// The list's place.
    pub cursor: Cursor,
    /// Some harnesses are still being read.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub partial: Option<True>,
    /// Which.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pending: Option<Vec<HarnessId>>,
}

/// `ai.localix/prompt` on the `user_message` of a prompt sent with an `idempotencyKey`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
#[serde(rename_all = "camelCase")]
pub struct PromptMeta {
    /// The key the client sent.
    pub idempotency_key: String,
}

/// `ai.localix/place` in every session update the daemon sends: the turn it belongs to and, on
/// what the agent said or did, the answer. Ids are opaque, given once and the same wherever
/// the update is sent again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct PlaceMeta {
    /// The turn.
    pub turn: String,
    /// The answer.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub answer: Option<String>,
}

/// A subagent's launch, as the update that launches it names it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SubagentLaunch {
    /// What the harness calls the subagent.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<String>,
}

/// A non-empty text: the launch id of [`SubagentMeta`].
fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

crate::wire::text!(
    /// A tool call's id that launched a subagent.
    LaunchId,
    "a launch id",
    non_empty
);

/// `ai.localix/subagent` on an update made by or launching a subagent the harness runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SubagentMeta {
    /// The launch the update belongs to.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub parent: Option<LaunchId>,
    /// This update launches a subagent.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub launch: Option<SubagentLaunch>,
    /// The subagent's report.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub report: Option<String>,
    /// It runs in the background.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub background: Option<True>,
}

/// `ai.localix/at`: when the daemon first saw an update, in milliseconds since the epoch.
pub type AtMeta = Count;
/// `ai.localix/approvals` on a mode value: `false` when the agent acts without asking under it.
pub type ApprovalsMeta = False;
/// `ai.localix/terminals` under a v1 client's `clientCapabilities._meta` (`{}`): it takes a
/// command's output as `_ai.localix/session/terminal` and keeps a tool call's `terminal` item,
/// which v1 cannot say otherwise (D3). A v2 client has them as ACP's own updates.
pub type TerminalsMeta = Meta;
/// `ai.localix/state` under a v1 client's `clientCapabilities._meta` (`{}`): it takes each ACP v2
/// `state_update` (what runs in the foreground and in the background) as
/// `_ai.localix/session/state`, which v1 cannot say otherwise (D3). A v2 client has them as ACP's
/// own updates.
pub type StateMeta = Meta;

crate::wire::objects!(
    DaemonMeta,
    HarnessMeta,
    HarnessPick,
    TurnMeta,
    ListMeta,
    PromptMeta,
    PlaceMeta,
    SubagentLaunch,
    SubagentMeta,
);

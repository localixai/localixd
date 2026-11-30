//! What each v1 party advertised at `initialize`, kept for the connection: it gates what the
//! translator may send a v1 client (`protocol_v1_initialization`, "Client capabilities") and
//! which v1 methods it may ask of a v1 harness ("Agent capabilities"). v2 dropped most of these
//! markers because the features became baseline (ACP v2 migration, "Complete v1 → v2 capability
//! mapping"), so the translator holds them instead of passing them on.

use crate::json::marker;
use localixd_contracts::meta::MetaKey;
use serde_json::Value;

/// A v1 client's capabilities (`v1.schema.json` `$defs/ClientCapabilities`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per v1 marker, each read on its own; the schema's own shape"
)]
pub(crate) struct ClientCaps {
    /// `plan`: plan operations (`plan_update`, `plan_removed`) instead of the legacy `plan`.
    pub(crate) plan: bool,
    /// `subagents`: `subagent_update`, `session_message*` and `session` tool call content.
    pub(crate) subagents: bool,
    /// `session.notices`: `notice` updates.
    pub(crate) notices: bool,
    /// `session.compaction`: `compaction_update` and `compaction_summary_chunk`.
    pub(crate) compaction: bool,
    /// `session.configOptions.boolean`: boolean config options.
    pub(crate) booleans: bool,
    /// `elicitation`: `elicitation/create` and `elicitation/complete`.
    pub(crate) elicitation: bool,
    /// `_meta["ai.localix/terminals"]`, ours: a command's output as `_ai.localix/session/terminal`
    /// and a tool call's `terminal` item, which v1's schema has no update kind for (D3).
    pub(crate) terminals: bool,
    /// `_meta["ai.localix/state"]`, ours: each `state_update` (the foreground state and the work
    /// beside it) as `_ai.localix/session/state`, which v1's schema has no update kind for (D3).
    pub(crate) state: bool,
}

impl ClientCaps {
    /// Read from a v1 `initialize`'s `clientCapabilities`.
    pub(crate) fn read(caps: &Value) -> Self {
        Self {
            plan: marker(caps, &["plan"]),
            subagents: marker(caps, &["subagents"]),
            notices: marker(caps, &["session", "notices"]),
            compaction: marker(caps, &["session", "compaction"]),
            booleans: marker(caps, &["session", "configOptions", "boolean"]),
            elicitation: marker(caps, &["elicitation"]),
            terminals: marker(caps, &["_meta", MetaKey::Terminals.as_str()]),
            state: marker(caps, &["_meta", MetaKey::State.as_str()]),
        }
    }
}

/// A v1 harness's capabilities (`v1.schema.json` `$defs/AgentCapabilities`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per v1 marker, each read on its own; the schema's own shape"
)]
pub(crate) struct HarnessCaps {
    /// `loadSession`: `session/load`, a resume with replay.
    pub(crate) load: bool,
    /// `sessionCapabilities.resume`: `session/resume`, without replay.
    pub(crate) resume: bool,
    /// `sessionCapabilities.list`: `session/list`.
    pub(crate) list: bool,
    /// `sessionCapabilities.close`: `session/close`.
    pub(crate) close: bool,
    /// `sessionCapabilities.delete`: `session/delete`.
    pub(crate) delete: bool,
    /// `auth.logout`: `logout`.
    pub(crate) logout: bool,
}

impl HarnessCaps {
    /// Read from a v1 `initialize` answer's `agentCapabilities`.
    pub(crate) fn read(caps: &Value) -> Self {
        Self {
            load: marker(caps, &["loadSession"]),
            resume: marker(caps, &["sessionCapabilities", "resume"]),
            list: marker(caps, &["sessionCapabilities", "list"]),
            close: marker(caps, &["sessionCapabilities", "close"]),
            delete: marker(caps, &["sessionCapabilities", "delete"]),
            logout: marker(caps, &["auth", "logout"]),
        }
    }
}

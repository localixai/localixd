//! A decision on every enum and tagged union of the official schema, by its definition's name: the
//! whole of it, for what the daemon passes on without reading, or each value of its tag, for what
//! it branches on. The types cannot see these (ACP v2's enums are open: a `_`-prefixed or future
//! value is any string), so `tests/protocol.rs` reads them from the schema.

use super::tags::{CONTENT_V2, SESSION_UPDATES_V2, TURN_STATES_V2};
use super::{Support, done, todo};

/// How the daemon stands to one enum or tagged union.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnumDecision {
    /// The whole of it.
    All(Support),
    /// Each value of the tag, by the tag's name.
    Tagged(&'static str, &'static [(&'static str, Support)]),
}

const fn move_on(why: &'static str) -> EnumDecision {
    EnumDecision::All(todo(why))
}

const PASSED_ON: EnumDecision = move_on("passed on");

/// Of the unstable draft, carried by nothing the daemon serves or sends yet.
const UNSTABLE: EnumDecision =
    move_on("unstable in the draft; with the method or update that carries it");

/// Every enum and tagged union of the v2 schema.
pub const ENUMS_V2: &[(&str, EnumDecision)] = &[
    ("AuthState", UNSTABLE),
    ("CursorAnchor", UNSTABLE),
    ("CursorAnchorPosition", UNSTABLE),
    (
        "InitialSessionConfigOption",
        EnumDecision::Tagged(
            "type",
            &[
                (
                    "id",
                    done("a select's value: the picker's `<harness>/<model>`, the rest passed on"),
                ),
                (
                    "boolean",
                    done("passed on to the harness, or set after the session is made"),
                ),
            ],
        ),
    ),
    ("LlmProtocol", UNSTABLE),
    ("SessionArchiveFilter", UNSTABLE),
    ("SessionStatus", UNSTABLE),
    (
        "AuthMethod",
        move_on("agent methods through auth/login; terminal ones for local clients"),
    ),
    ("AvailableCommand", PASSED_ON),
    ("AvailableCommandInput", PASSED_ON),
    (
        "BackgroundWork",
        move_on("background work in state snapshots"),
    ),
    ("CompactionStatus", PASSED_ON),
    ("ContentBlock", EnumDecision::Tagged("type", CONTENT_V2)),
    (
        "CreateElicitationRequest",
        move_on("forms to the watchers that fill them; links offered to harnesses"),
    ),
    (
        "CreateElicitationResponse",
        move_on("the daemon answers cancel when nobody can"),
    ),
    ("DiffChange", PASSED_ON),
    ("DiffFileType", PASSED_ON),
    ("DiffPatchFormat", PASSED_ON),
    ("ElicitationPropertySchema", PASSED_ON),
    ("ElicitationSchemaType", PASSED_ON),
    (
        "ErrorCode",
        move_on("the core and the SDK raise them; -32022 for an unsupported version"),
    ),
    ("IconTheme", PASSED_ON),
    (
        "IdleStateUpdate",
        move_on("the stop reason of a turn, to every watcher"),
    ),
    ("McpServer", move_on("stdio local only, http checked (S1)")),
    ("MultiSelectItems", PASSED_ON),
    ("NoticeSeverity", PASSED_ON),
    ("PermissionOptionKind", PASSED_ON),
    ("PlanEntryPriority", PASSED_ON),
    ("PlanEntryStatus", PASSED_ON),
    ("PlanUpdateContent", PASSED_ON),
    (
        "ReplayFrom",
        move_on(
            "`start` all; `_ai.localix/after` after a cursor; `_ai.localix/tail` the newest part",
        ),
    ),
    (
        "RequestPermissionOutcome",
        move_on("the daemon answers cancelled when nobody can"),
    ),
    (
        "RequestPermissionSubject",
        move_on("tool calls and commands, to every watcher"),
    ),
    ("Role", PASSED_ON),
    ("SessionConfigOption", move_on("select and boolean")),
    (
        "SessionConfigOptionCategory",
        move_on("`model` read for the picker"),
    ),
    (
        "SessionUpdate",
        EnumDecision::Tagged("sessionUpdate", SESSION_UPDATES_V2),
    ),
    (
        "SetSessionConfigOptionRequest",
        move_on("`id` for selects, `boolean`"),
    ),
    ("StateUpdate", EnumDecision::Tagged("state", TURN_STATES_V2)),
    ("StringFormat", PASSED_ON),
    (
        "SystemPromptMode",
        move_on("passed on to harnesses that take it"),
    ),
    ("ToolCallContent", PASSED_ON),
    ("ToolCallStatus", PASSED_ON),
    ("ToolKind", PASSED_ON),
];

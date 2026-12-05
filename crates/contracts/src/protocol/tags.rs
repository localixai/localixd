//! What reaches the clients of each kind of update, turn state and content type, and what the
//! daemon advertises. Capabilities are dotted paths to a
//! leaf of the v2 capabilities objects.

use super::{DONE, Support, UNSTABLE, done, todo};

/// Each kind of `session/update` (`sessionUpdate`); in v2 none needs a client capability.
pub const SESSION_UPDATES_V2: &[(&str, Support)] = &[
    ("user_message_chunk", DONE),
    (
        "user_message",
        done("the inserted prompt, for every watcher"),
    ),
    ("agent_message_chunk", DONE),
    ("agent_message", DONE),
    ("agent_thought_chunk", DONE),
    ("agent_thought", DONE),
    (
        "state_update",
        done("the core follows the turn by it: a joining client gets it from its start"),
    ),
    ("tool_call_content_chunk", DONE),
    ("tool_call_update", DONE),
    ("terminal_update", DONE),
    ("terminal_output_chunk", DONE),
    ("plan_update", DONE),
    ("plan_removed", DONE),
    ("available_commands_update", DONE),
    (
        "config_option_update",
        done("folded into the daemon picker"),
    ),
    ("session_info_update", DONE),
    ("usage_update", DONE),
    ("notice", DONE),
    ("compaction_update", DONE),
    ("compaction_summary_chunk", DONE),
    (
        "replay_complete",
        done("ends the replay `session/resume` asked for"),
    ),
    (
        "subagent_update",
        done("folded: a child session is one launch tool call in its root's"),
    ),
    (
        "session_message",
        done("folded: to a child, its launch's input; from one, its launch's report"),
    ),
    (
        "session_message_chunk",
        todo("the whole `session_message` that follows says it"),
    ),
    ("cursor_update", UNSTABLE),
    ("prompt_suggestions_update", UNSTABLE),
];

/// Turn states as watchers get them (`state_update`'s `state`).
pub const TURN_STATES_V2: &[(&str, Support)] = &[
    ("running", DONE),
    (
        "idle",
        done("with the stop reason; the core says `error` itself when a harness process ends"),
    ),
    ("requires_action", done("as the harness reports it")),
    ("unknown", done("as the harness reports it")),
];

/// Content blocks (`type`).
pub const CONTENT_V2: &[(&str, Support)] = &[
    ("text", DONE),
    ("image", DONE),
    (
        "audio",
        todo("advertised once the harnesses behind the daemon all take it; told in words now"),
    ),
    (
        "resource",
        done("told in words to a harness without embedded context"),
    ),
    ("resource_link", DONE),
    ("skill", UNSTABLE),
];

/// What the daemon advertises to its v2 clients.
pub const AGENT_CAPABILITIES_V2: &[(&str, Support)] = &[
    ("session.prompt.image", DONE),
    ("session.prompt.audio", todo("see CONTENT_V2 audio")),
    ("session.prompt.embeddedContext", DONE),
    (
        "session.mcp.stdio",
        done("from devices granted `mcp.local` (S1)"),
    ),
    (
        "session.mcp.http",
        done("private addresses from devices granted `mcp.local` (S1)"),
    ),
    ("session.delete", DONE),
    (
        "session.additionalDirectories",
        todo("folders to be checked as the session folder is (S2)"),
    ),
    (
        "session.systemPrompt.mode.override",
        todo("passed on to harnesses that take it"),
    ),
    ("auth.status", UNSTABLE),
    (
        "session.options",
        done("`session/options`, and initial `configOptions` in `session/new`"),
    ),
    ("session.fork", UNSTABLE),
    ("session.archive", UNSTABLE),
    ("session.status", UNSTABLE),
    ("session.title", todo("see `session/set_title`")),
    (
        "session.mcp.acp",
        todo("MCP over ACP, from devices granted `mcp.local` (S1)"),
    ),
    ("session.prompt.skill.inline", UNSTABLE),
    ("providers", UNSTABLE),
];

/// What the daemon will offer its v2 harnesses.
pub const CLIENT_CAPABILITIES_V2: &[(&str, Support)] = &[
    (
        "auth.terminal",
        done("offered to every harness; its command told to devices with `agents.login` (S1)"),
    ),
    (
        "elicitation.form",
        done("offered to every harness; to the watchers who can fill forms"),
    ),
    (
        "elicitation.url",
        done("offered to every harness; links to every watcher"),
    ),
    ("session.commands.skill", UNSTABLE),
    ("session.promptSuggestions.image", UNSTABLE),
    ("session.promptSuggestions.audio", UNSTABLE),
    ("session.promptSuggestions.embeddedContext", UNSTABLE),
];

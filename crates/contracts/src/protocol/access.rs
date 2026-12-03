//! What each method needs of the connection's device (S1). The core checks it in one place before
//! any handler runs. Closing only stops this client watching; the turn it would cancel as the last
//! watcher is cancelled only for a device that may cancel.

use super::{MethodAccess, Target};
use crate::access::Capability::{
    AgentsLogin, DaemonUpdate, DevicesManage, FilesRead, FilesWrite, GitWrite, SessionsCancel,
    SessionsConfigure, SessionsDelete, SessionsPrompt, SessionsRead, SessionsStart, UsageRead,
};

const fn needs(capability: crate::access::Capability, target: Target) -> MethodAccess {
    MethodAccess::Needs(capability, target)
}

const ONLY_STOPS: MethodAccess = MethodAccess::Free("only stops what this connection receives");

/// What each v2 method needs.
pub const AGENT_ACCESS_V2: &[(&str, MethodAccess)] = &[
    (
        "initialize",
        MethodAccess::Free("says who the daemon is and what this connection may do"),
    ),
    ("auth/login", needs(AgentsLogin, Target::Harness)),
    ("auth/logout", needs(AgentsLogin, Target::Harness)),
    ("session/new", needs(SessionsStart, Target::New)),
    (
        "session/set_config_option",
        needs(SessionsConfigure, Target::Option),
    ),
    ("session/prompt", needs(SessionsPrompt, Target::Session)),
    ("session/cancel", needs(SessionsCancel, Target::Session)),
    ("session/list", needs(SessionsRead, Target::Nothing)),
    ("session/delete", needs(SessionsDelete, Target::Session)),
    ("session/resume", needs(SessionsRead, Target::Open)),
    ("session/close", needs(SessionsRead, Target::Session)),
    ("tool_call/cancel", needs(SessionsCancel, Target::Session)),
    ("terminal/cancel", needs(SessionsCancel, Target::Session)),
    // What `session/new` needs, for the same folder and harness: it may start a harness to
    // learn what a session would start with, which only a device that may start one may.
    ("session/options", needs(SessionsStart, Target::New)),
    ("session/fork", needs(SessionsStart, Target::Session)),
    ("session/archive", needs(SessionsDelete, Target::Session)),
    ("session/unarchive", needs(SessionsDelete, Target::Session)),
    ("session/status", needs(SessionsRead, Target::Session)),
    ("session/set_title", needs(SessionsPrompt, Target::Session)),
    ("auth/status", needs(AgentsLogin, Target::Harness)),
    ("providers/list", needs(AgentsLogin, Target::Harness)),
    ("providers/set", needs(AgentsLogin, Target::Harness)),
    ("providers/disable", needs(AgentsLogin, Target::Harness)),
    ("mcp/message", needs(SessionsPrompt, Target::Session)),
];

/// What each method of ours needs.
pub const EXTENSION_ACCESS: &[(&str, MethodAccess)] = &[
    (
        "_ai.localix/harnesses/list",
        MethodAccess::Free("names, states and install hints: what initialize says"),
    ),
    (
        "_ai.localix/harnesses/refresh",
        needs(SessionsStart, Target::Nothing),
    ),
    (
        "_ai.localix/harnesses/available",
        needs(DaemonUpdate, Target::Nothing),
    ),
    (
        "_ai.localix/harnesses/add",
        needs(DaemonUpdate, Target::Nothing),
    ),
    (
        "_ai.localix/harnesses/remove",
        needs(DaemonUpdate, Target::Nothing),
    ),
    ("_ai.localix/files/list", needs(FilesRead, Target::Root)),
    ("_ai.localix/files/read", needs(FilesRead, Target::Root)),
    ("_ai.localix/files/write", needs(FilesWrite, Target::Root)),
    ("_ai.localix/files/watch", needs(FilesRead, Target::Root)),
    ("_ai.localix/files/unwatch", ONLY_STOPS),
    ("_ai.localix/git/status", needs(FilesRead, Target::Root)),
    ("_ai.localix/git/diff", needs(FilesRead, Target::Root)),
    ("_ai.localix/files/mkdir", needs(FilesWrite, Target::Root)),
    ("_ai.localix/files/rename", needs(FilesWrite, Target::Root)),
    ("_ai.localix/files/delete", needs(FilesWrite, Target::Root)),
    ("_ai.localix/files/search", needs(FilesRead, Target::Root)),
    ("_ai.localix/git/branches", needs(FilesRead, Target::Root)),
    ("_ai.localix/git/log", needs(FilesRead, Target::Root)),
    ("_ai.localix/git/stage", needs(GitWrite, Target::Root)),
    ("_ai.localix/git/unstage", needs(GitWrite, Target::Root)),
    ("_ai.localix/git/commit", needs(GitWrite, Target::Root)),
    ("_ai.localix/git/checkout", needs(GitWrite, Target::Root)),
    ("_ai.localix/git/discard", needs(GitWrite, Target::Root)),
    ("_ai.localix/usage/list", needs(UsageRead, Target::Nothing)),
    (
        "_ai.localix/usage/refresh",
        needs(UsageRead, Target::Nothing),
    ),
    ("_ai.localix/usage/watch", needs(UsageRead, Target::Nothing)),
    ("_ai.localix/usage/unwatch", ONLY_STOPS),
    (
        "_ai.localix/machine/info",
        MethodAccess::Free("the kind of machine: system, processor, memory, the daemon's version"),
    ),
    (
        "_ai.localix/session/rename",
        needs(SessionsPrompt, Target::Session),
    ),
    (
        "_ai.localix/session/history",
        needs(SessionsRead, Target::Session),
    ),
    (
        "_ai.localix/sessions/since",
        needs(SessionsRead, Target::Nothing),
    ),
    (
        "_ai.localix/devices/invite",
        needs(DevicesManage, Target::Nothing),
    ),
    // Every device sees its own row; the others only with devices.manage.
    (
        "_ai.localix/devices/list",
        MethodAccess::Free("its own row to any device; every row only to a manager"),
    ),
    (
        "_ai.localix/devices/revoke",
        needs(DevicesManage, Target::Nothing),
    ),
];

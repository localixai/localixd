//! How a harness signs in, as a client reads it in the harness's detail
//! (`_ai.localix/harnesses/list`): each method the harness's own `initialize` advertised, by its
//! id, name and kind. A client signs the harness in with ACP's `auth/login`, naming the harness in
//! `_meta["ai.localix/harness"]`; the daemon passes the call through and keeps no credential (S8).
//! A `terminal` method is not passed to `auth/login` (ACP: the client runs the agent's program
//! for it): its [`TerminalSignIn`] says what to run on the daemon's machine, in the shape of ACP's
//! own program to run (`McpServerStdio`: `command`, `args`, `env`).

use serde::{Deserialize, Serialize};

use crate::wire::present;

/// How a sign-in method is carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMethodKind {
    /// The harness signs the person in itself when asked (`auth/login`): a browser it opens,
    /// a code it prints, or a link and a form it asks the client for, tied to that request.
    Agent,
    /// The person runs the harness's command in a terminal to sign in.
    Terminal,
    /// Another kind the harness names, which a client may not know how to carry out.
    Other,
}

/// One way a harness signs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HarnessAuthMethod {
    /// The method's id, as `auth/login` names it.
    pub id: String,
    /// Its name, to show.
    pub name: String,
    /// What it does, when the harness says.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// How it is carried out.
    pub kind: AuthMethodKind,
    /// For a `terminal` method, what to run for it on the daemon's machine; absent for any other
    /// kind, for a harness that cannot run here, and for a device that may not sign the harness
    /// in (`agents.login`, S1).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal: Option<TerminalSignIn>,
}

/// A terminal sign-in: the harness's own program as the daemon starts it, followed by the
/// method's arguments, run by the person in an interactive terminal on the daemon's machine. A
/// zero exit status is a sign-in made (ACP `AuthMethodTerminal`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TerminalSignIn {
    /// The program, as the harness's definition names it.
    pub command: String,
    /// The rest of the harness's argv, then the method's `args`.
    pub args: Vec<String>,
    /// The variables to set beside the terminal's own: those the harness's definition sets
    /// (`env`, and `bind`'s paths), then the method's `env`, a later one of a name winning. The
    /// daemon's environment a definition passes (`passEnv`) is not repeated: it is the machine's.
    pub env: Vec<TerminalVariable>,
}

/// One variable of a terminal sign-in, as ACP's `EnvVariable` has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TerminalVariable {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
}

crate::wire::objects!(HarnessAuthMethod, TerminalSignIn, TerminalVariable);

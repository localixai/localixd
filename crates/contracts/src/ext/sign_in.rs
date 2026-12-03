//! How a harness signs in, as a client reads it in the harness's detail
//! (`_ai.localix/harnesses/list`): each method the harness's own `initialize` advertised, by its
//! id, name and kind. A client signs the harness in with ACP's `auth/login`, naming the harness in
//! `_meta["ai.localix/harness"]`; the daemon passes the call through and keeps no credential (S8).

use serde::{Deserialize, Serialize};

use crate::wire::present;

/// How a sign-in method is carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMethodKind {
    /// The harness signs the person in itself when asked (`auth/login`): a browser it opens,
    /// a code it prints.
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
}

crate::wire::objects!(HarnessAuthMethod);

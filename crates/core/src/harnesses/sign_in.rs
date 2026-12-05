//! How a harness signs in, from its `initialize` answer's `authMethods`: each read as ACP's
//! `AuthMethod` and kept by its id, name and kind for clients (`HarnessDetail.authMethods`), for
//! as long as the daemon runs. A method that does not read as ACP's is left out. A `terminal`
//! method (listed because the daemon says `auth.terminal` at `initialize`, `start.rs`) keeps what
//! a client runs for it: the harness's own argv as the daemon starts it, the method's `args`
//! after it, and the variables its definition sets with the method's `env` (S3); a device that
//! may not sign the harness in is told the method without it ([`for_device`]). A method with no
//! `type` is read as the agent kind, as ACP's first version wrote one.

use std::collections::BTreeMap;

use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant};
use localixd_contracts::acp::{AuthMethod, AuthMethodTerminal};
use localixd_contracts::ext::harnesses::HarnessDetail;
use localixd_contracts::ext::sign_in::{
    AuthMethodKind, HarnessAuthMethod, TerminalSignIn, TerminalVariable,
};
use localixd_contracts::ids::HarnessId;
use serde_json::Value;

use super::{HarnessEntry, Pool};
use crate::access::{Need, decision_for};

/// The methods `answer` (an `initialize` result) advertises, in its order; a terminal one with
/// what `entry`'s harness runs for it.
pub(super) fn methods(answer: &Value, entry: Option<&HarnessEntry>) -> Vec<HarnessAuthMethod> {
    let Some(listed) = answer.get("authMethods").and_then(Value::as_array) else {
        return Vec::new();
    };
    (listed.iter())
        .filter_map(|method| serde_json::from_value::<AuthMethod>(typed(method)?).ok())
        .filter_map(|method| self::method(method, entry))
        .collect()
}

/// `method` with the `type` ACP reads it by: one without a type is the agent kind, as ACP's
/// first version wrote every agent method (and as some harnesses still answer the second), its
/// `id` the `methodId`. None for what is not an object.
fn typed(method: &Value) -> Option<Value> {
    let mut map = method.as_object()?.clone();
    if !map.contains_key("type") {
        map.insert("type".to_owned(), Value::from("agent"));
        if !map.contains_key("methodId")
            && let Some(id) = map.remove("id")
        {
            map.insert("methodId".to_owned(), id);
        }
    }
    Some(Value::Object(map))
}

/// One method as clients read it; a kind ACP adds later (its enum is `#[non_exhaustive]`) is
/// left out.
fn method(method: AuthMethod, entry: Option<&HarnessEntry>) -> Option<HarnessAuthMethod> {
    Some(match method {
        AuthMethod::Agent(agent) => HarnessAuthMethod {
            id: agent.method_id.0.to_string(),
            name: agent.name,
            description: agent.description,
            kind: AuthMethodKind::Agent,
            terminal: None,
        },
        AuthMethod::Terminal(terminal) => HarnessAuthMethod {
            terminal: entry.and_then(|entry| run(entry, &terminal)),
            id: terminal.method_id.0.to_string(),
            name: terminal.name,
            description: terminal.description,
            kind: AuthMethodKind::Terminal,
        },
        AuthMethod::Other(other) => HarnessAuthMethod {
            id: other.method_id.0.to_string(),
            name: other.name,
            description: None,
            kind: AuthMethodKind::Other,
            terminal: None,
        },
        _ => return None,
    })
}

/// What a client runs for `terminal`: the harness's argv and the method's args, the variables
/// its definition sets and the method's, a later one of a name winning (ACP: "These values
/// override same-named variables in the base launch configuration"). None for a harness that
/// cannot run here.
fn run(entry: &HarnessEntry, terminal: &AuthMethodTerminal) -> Option<TerminalSignIn> {
    let launch = entry.launch.as_ref()?;
    let (command, rest) = launch.argv.split_first()?;
    let mut env: BTreeMap<&str, &str> = (entry.checked.set_env.iter())
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    for variable in &terminal.env {
        env.insert(&variable.name, &variable.value);
    }
    Some(TerminalSignIn {
        command: command.clone(),
        args: rest.iter().chain(&terminal.args).cloned().collect(),
        env: (env.into_iter())
            .map(|(name, value)| TerminalVariable {
                name: name.to_owned(),
                value: value.to_owned(),
            })
            .collect(),
    })
}

/// `detail` as a device with `grant` is told it: a terminal method's command only to one that may
/// sign the harness in (`agents.login`, S1), since it names the person's folders and the
/// variables the definition sets; to none when there is no grant (a connection gone).
#[must_use]
pub fn for_device(mut detail: HarnessDetail, grant: Option<&DeviceGrant>) -> HarnessDetail {
    let need = Need {
        capability: Capability::AgentsLogin,
        target: AskTarget {
            folder: None,
            harness: Some(detail.summary.id.clone()),
        },
    };
    if grant.is_none_or(|grant| decision_for(grant, &need, false) == Decision::Deny) {
        for method in detail.auth_methods.iter_mut().flatten() {
            method.terminal = None;
        }
    }
    detail
}

impl Pool {
    /// How `harness` signs in, as its last `initialize` of this run said; none before it was
    /// started, or when it named none.
    #[must_use]
    pub fn auth_methods(&self, harness: &HarnessId) -> Option<&[HarnessAuthMethod]> {
        (self.auth.get(harness))
            .map(Vec::as_slice)
            .filter(|methods| !methods.is_empty())
    }

    /// Keeps `methods` as `harness`'s; whether they differ from what was known.
    pub(super) fn signs_in(
        &mut self,
        harness: &HarnessId,
        methods: Vec<HarnessAuthMethod>,
    ) -> bool {
        let before = self.auth.insert(harness.clone(), methods);
        before.unwrap_or_default() != *self.auth.get(harness).map_or(&Vec::new(), |now| now)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_method_without_a_type_is_the_agent_kind() {
        // Some harnesses answer v2 with each method as v1 wrote it, no `type`: ACP's own
        // reading of that is the agent kind, and a method left out is one the person can't use.
        let answer = json!({ "authMethods": [
            { "methodId": "oauth-personal", "name": "Log in with Google" },
            { "id": "api-key", "name": "API key", "description": "A key" },
            { "type": "agent", "methodId": "plain", "name": "Plain" },
        ]});
        let read = methods(&answer, None);
        let ids: Vec<&str> = read.iter().map(|method| method.id.as_str()).collect();
        assert_eq!(ids, ["oauth-personal", "api-key", "plain"]);
        assert!(
            read.iter()
                .all(|method| method.kind == AuthMethodKind::Agent)
        );
        assert_eq!(read[1].description.as_deref(), Some("A key"));
    }

    #[test]
    fn a_method_that_reads_as_nothing_is_still_left_out() {
        let answer =
            json!({ "authMethods": [{ "name": "No id" }, "text", { "type": "terminal" }] });
        assert_eq!(methods(&answer, None), Vec::<HarnessAuthMethod>::new());
    }
}

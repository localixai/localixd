//! How a harness signs in, from its `initialize` answer's `authMethods`: each read as ACP's
//! `AuthMethod` and kept by its id, name and kind for clients (`HarnessDetail.authMethods`), for
//! as long as the daemon runs. A method that does not read as ACP's is left out.

use localixd_contracts::acp::AuthMethod;
use localixd_contracts::ext::sign_in::{AuthMethodKind, HarnessAuthMethod};
use localixd_contracts::ids::HarnessId;
use serde_json::Value;

use super::Pool;

/// The methods `answer` (an `initialize` result) advertises, in its order.
pub(super) fn methods(answer: &Value) -> Vec<HarnessAuthMethod> {
    let Some(listed) = answer.get("authMethods").and_then(Value::as_array) else {
        return Vec::new();
    };
    (listed.iter())
        .filter_map(|method| serde_json::from_value::<AuthMethod>(method.clone()).ok())
        .filter_map(method)
        .collect()
}

/// One method as clients read it; a kind ACP adds later (its enum is `#[non_exhaustive]`) is
/// left out.
fn method(method: AuthMethod) -> Option<HarnessAuthMethod> {
    Some(match method {
        AuthMethod::Agent(agent) => HarnessAuthMethod {
            id: agent.method_id.0.to_string(),
            name: agent.name,
            description: agent.description,
            kind: AuthMethodKind::Agent,
        },
        AuthMethod::Terminal(terminal) => HarnessAuthMethod {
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
        },
        _ => return None,
    })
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

//! The cases of the extension's advertisement (site/content/docs/protocol.md "The extension"): the daemon
//! advertises `ai.localix/protocol` under its `initialize` answer's `capabilities._meta` to every
//! client, and sends a client the `_ai.localix/*` notifications only when that client advertised
//! the same key in its own `capabilities._meta` (ACP v2 extensibility: "Both sides advertise an
//! extension under the same namespaced key"; "Implementations MUST NOT infer peer support from
//! their own schema selection", <https://agentclientprotocol.com/protocol/v2/draft/extensibility>).
//! The two cases take the same steps; only the client's advertisement differs.

use localixd_conformance::{Daemon, Direction, Outcome, ensure};
use localixd_contracts::meta::{LOCALIX_PROTOCOL, METHOD_PREFIX, PROTOCOL, advertisement};
use serde_json::{Value, json};

/// A client that does not advertise the extension (a plain ACP client): it is answered as any
/// other, its calls of `_ai.localix/*` methods are answered too, and it is sent no notification
/// of ours; a session's first turn, which tells an advertising client
/// `_ai.localix/sessions/changed`, tells it nothing of ours.
pub(crate) fn extension_plain_client_hears_plain_acp(daemon: &mut Daemon) -> Outcome {
    let ours = steps(daemon, &json!({}))?;
    ensure(ours.is_empty(), || {
        format!("a plain client was sent {ours:?}")
    })
}

/// The same steps by a client that advertises the extension: it is told
/// `_ai.localix/sessions/changed` of the session it made.
pub(crate) fn extension_advertised_client_hears_ours(daemon: &mut Daemon) -> Outcome {
    let ours = steps(daemon, &json!({ "_meta": advertisement() }))?;
    ensure(
        ours.iter()
            .any(|method| method == "_ai.localix/sessions/changed"),
        || format!("an advertising client was sent only {ours:?}"),
    )
}

/// `initialize` with `capabilities`, the daemon's advertisement checked, a method of ours
/// called, a session made and given a turn (the list hears of it then); the methods of the
/// notifications of ours the client was sent.
fn steps(
    daemon: &mut Daemon,
    capabilities: &Value,
) -> Result<Vec<String>, localixd_conformance::Failure> {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let init = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": info });
    let answer = daemon.request("initialize", &init)?;
    let advertised = &answer["result"]["capabilities"]["_meta"][PROTOCOL];
    ensure(*advertised == LOCALIX_PROTOCOL, || {
        format!("the daemon does not advertise {PROTOCOL}: {answer}")
    })?;
    let harnesses = daemon.request("_ai.localix/harnesses/list", &json!({}))?;
    ensure(harnesses["result"]["harnesses"].is_array(), || {
        format!("a method of ours, unanswered: {harnesses}")
    })?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    ensure(made["result"]["sessionId"].is_string(), || {
        format!("no session: {made}")
    })?;
    crate::reopen::turn(daemon, &made["result"]["sessionId"], "hi")?;
    let ours = daemon
        .trace()
        .messages()
        .filter(|(direction, message)| {
            *direction == Direction::FromDaemon && message.get("id").is_none()
        })
        .filter_map(|(_, message)| message["method"].as_str())
        .filter(|method| method.starts_with(METHOD_PREFIX))
        .map(str::to_owned)
        .collect();
    Ok(ours)
}

/// What of the cases' traces is noise or an id: the session's and its turn's moments and the
/// list's cursor, its id and folder, its stream's cursors and its prompt's idempotency key.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        "extension_plain_client_hears_plain_acp" | "extension_advertised_client_hears_ours" => {
            Some((
                &[
                    "/params/session/updatedAt",
                    "/params/session/_meta/ai.localix~1turn/since",
                    "/params/_meta/ai.localix~1at",
                    "/params/cursor",
                ],
                &[
                    "/params/cwd",
                    "/params/sessionId",
                    "/params/session/cwd",
                    "/params/_meta/ai.localix~1cursor",
                    "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
                    "/result/sessionId",
                ],
            ))
        }
        _ => None,
    }
}

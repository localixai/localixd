//! The cases of the usage family (site/content/docs/protocol.md "`_ai.localix/usage/list`"): the conformance
//! home's harness has no `limits`, so it is listed `unavailable`, `not-supported`; a watch, a
//! refresh (which reads nothing and answers what the board holds) and an unwatch answer, and
//! parameters the contract does not allow are refused. A harness that says its usage is
//! `tests/usage.rs`'s.

use localixd_conformance::{Daemon, Failure, Outcome, ensure};
use serde_json::{Value, json};

fn result(answer: &Value) -> Result<Value, Failure> {
    ensure(answer.get("result").is_some(), || {
        format!("refused: {answer}")
    })?;
    Ok(answer["result"].clone())
}

/// Listed, watched, looked at again and unwatched.
pub(crate) fn usage_listed_watched_and_refreshed(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info });
    daemon.request("initialize", &init)?;
    let listed = result(&daemon.request("_ai.localix/usage/list", &json!({}))?)?;
    let fake = listed["usage"]
        .as_array()
        .and_then(|usage| usage.iter().find(|one| one["harness"] == "fake"));
    ensure(
        fake.is_some_and(|fake| fake["state"] == "unavailable"),
        || format!("{listed}"),
    )?;
    result(&daemon.request("_ai.localix/usage/watch", &json!({}))?)?;
    result(&daemon.request("_ai.localix/usage/refresh", &json!({}))?)?;
    result(&daemon.request("_ai.localix/usage/unwatch", &json!({}))?)?;
    let wrong = json!({ "_meta": "yes" });
    let refused = daemon.request("_ai.localix/usage/refresh", &wrong)?;
    ensure(refused["error"]["code"] == -32602, || format!("{refused}"))
}

/// What a case compares but for: the figure's moment and age (one harness, `fake`), and the
/// refusal's `data`, which is zod's issue tree in Bun and serde's message here for every family
/// whose params are not checked by a type of its own.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        "usage_listed_watched_and_refreshed" => Some((
            &[
                "/result/usage/0/checkedAt",
                "/result/usage/0/ageMs",
                "/error/data",
            ],
            &[],
        )),
        _ => None,
    }
}

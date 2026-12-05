//! The cases, each the behaviour `site/content/docs/protocol.md`, "Sessions", states, written
//! as a client would check it; the recorded trace then holds every byte of it.

// The access cases live in `access.rs`; the macro in `conformance.rs` finds every case here.
pub(crate) use crate::access::{
    access_ask_nobody_refused, access_changed_told, access_folder_outside_refused,
    access_link_outside_refused, access_own_folder_refused, access_relative_folder_refused,
    access_viewer_refused,
};
pub(crate) use crate::acp::{
    elicitation_form_answered, elicitation_link_completed, session_options_and_initial_values,
    session_renamed_told, tool_and_terminal_cancel_passed,
};
use localixd_conformance::{Daemon, Failure, Outcome, ensure};
use serde_json::{Value, json};

pub(crate) use crate::bytes::files_bytes_written_and_read;
pub(crate) use crate::detected::{
    harnesses_detected_from_cache, harnesses_refresh_finds_installed,
};
pub(crate) use crate::extension::{
    extension_advertised_client_hears_ours, extension_plain_client_hears_plain_acp,
};
pub(crate) use crate::history::session_history_expired_mark;
pub(crate) use crate::machine::{
    files_made_moved_deleted, files_viewer_reads_only, files_watch_told, files_write_list_read,
    git_approver_refused, git_read_and_changed, machine_info_and_harnesses,
    params_refused_by_the_contract,
};
pub(crate) use crate::moves::session_moved_by_a_plain_client;
pub(crate) use crate::reopen::session_reopen_without_replay;
pub(crate) use crate::restart::session_reopened_by_a_new_daemon;
pub(crate) use crate::rules::{
    session_options_mark_unguarded_modes, session_updates_mark_subagents,
};
pub(crate) use crate::sign_in::{sign_in_link_and_form_answered, sign_in_terminal_method_listed};
pub(crate) use crate::tail::session_open_from_tail;
pub(crate) use crate::usage::usage_listed_watched_and_refreshed;
pub(crate) use crate::v1::{
    initialize_v1, initialize_version_zero_refused, v1_client_through_v2_harness,
    v2_client_through_v1_harness,
};

/// The client the suite says it is.
fn info() -> Value {
    json!({ "name": "localixd-conformance", "version": "0" })
}

/// `initialize` in v2: answered in v2, with the daemon's own `_meta` (its version, protocol and
/// harnesses: here the fake alone, ready) and the local device's whole grant.
pub(crate) fn initialize_v2(daemon: &mut Daemon) -> Outcome {
    let answer = daemon.request(
        "initialize",
        &json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info() }),
    )?;
    let result = &answer["result"];
    ensure(result["protocolVersion"] == 2, || {
        format!("not v2: {answer}")
    })?;
    let meta = &result["_meta"]["ai.localix/daemon"];
    ensure(
        meta["protocol"] == localixd_contracts::meta::LOCALIX_PROTOCOL,
        || format!("protocol: {meta}"),
    )?;
    ensure(
        meta["harnesses"][0]["id"] == "fake" && meta["harnesses"][0]["state"] == "ready",
        || format!("harnesses: {meta}"),
    )?;
    ensure(meta["access"]["device"] == "local", || {
        format!("access: {meta}")
    })
}

/// What of a case's trace is noise (a moment, a cursor's random epoch) and what is a random id
/// or a temporary folder, renamed by first appearance (`Trace::lines`); a case not named here
/// compares every byte.
pub(crate) fn shape(case: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match case {
        // The moment the session was made, and the list's cursor (a random epoch per daemon).
        "session_new_through_harness" | "session_history_expired_mark" => (
            &["/params/session/updatedAt", "/params/cursor"],
            &[
                "/params/cwd",
                "/params/sessionId",
                "/params/session/cwd",
                "/result/sessionId",
            ],
        ),
        // The list's cursors (a random epoch per daemon) are ids: equal ones stay equal; the
        // sessions' moments are noise.
        "session_list_partial_then_pending" => (&[], LIST_CURSORS),
        // ... and the moments of each session's turn, which lists it.
        "session_list_from_memory" | "session_list_cwd_filter" | "sessions_since_reconnect" => (
            &[
                "/params/session/updatedAt",
                "/params/session/_meta/ai.localix~1turn/since",
                "/params/_meta/ai.localix~1at",
                "/result/sessions/0/updatedAt",
                "/result/sessions/1/updatedAt",
                "/result/sessions/2/updatedAt",
                "/result/sessions/0/_meta/ai.localix~1turn/since",
                "/result/sessions/1/_meta/ai.localix~1turn/since",
                "/result/sessions/2/_meta/ai.localix~1turn/since",
                "/result/changes/0/session/updatedAt",
                "/result/changes/0/session/_meta/ai.localix~1turn/since",
            ],
            LIST_IDS,
        ),
        _ => crate::access::shape(case),
    }
}

/// The arrays of a case whose order the contract leaves open: a list orders sessions by their
/// moment, and three sessions made in one millisecond may come in any order.
pub(crate) fn unordered(case: &str) -> &'static [&'static str] {
    match case {
        "session_list_from_memory" | "session_list_cwd_filter" | "sessions_since_reconnect" => {
            &["/result/sessions"]
        }
        _ => &[],
    }
}

/// Where the list's cursors are.
const LIST_CURSORS: &[&str] = &[
    "/params/cursor",
    "/result/cursor",
    "/result/changes/0/cursor",
    "/result/_meta/ai.localix~1list/cursor",
];

/// The cursors, where a session's id and folder are, and a turn's random ids (its stream's
/// cursors, its prompt's idempotency key).
const LIST_IDS: &[&str] = &[
    "/params/cursor",
    "/params/_meta/ai.localix~1cursor",
    "/params/update/_meta/ai.localix~1prompt/idempotencyKey",
    "/result/cursor",
    "/result/changes/0/cursor",
    "/result/_meta/ai.localix~1list/cursor",
    "/params/cwd",
    "/params/sessionId",
    "/params/session/cwd",
    "/result/sessionId",
];

/// `session/new` in the one harness: it reaches the fake agent and its answer comes back under the
/// daemon's own session id, with `ai.localix/harness` naming the harness (site/content/docs/protocol.md
/// "Starting one"); the list does not hear of it (`_ai.localix/sessions/changed`) before its
/// first turn.
pub(crate) fn session_new_through_harness(daemon: &mut Daemon) -> Outcome {
    daemon.request(
        "initialize",
        &json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info() }),
    )?;
    let cwd = daemon.home().work().display().to_string();
    let answer = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let result = &answer["result"];
    ensure(result["sessionId"].is_string(), || {
        format!("no session: {answer}")
    })?;
    ensure(
        result["_meta"]["ai.localix/harness"]["id"] == "fake",
        || format!("harness: {answer}"),
    )
}

/// `initialize`, as every case begins.
fn initialized(daemon: &mut Daemon) -> Outcome {
    let params = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info() });
    daemon.request("initialize", &params).map(drop)
}

/// The work folder as the system names it (the daemon keeps a session's folder so).
fn work(daemon: &Daemon) -> String {
    let work = daemon.home().work();
    std::fs::canonicalize(work)
        .unwrap_or_else(|_| work.to_path_buf())
        .display()
        .to_string()
}

/// The first `session/list` of a daemon: the harness is read now and the page does not wait for
/// it (`partial`, `pending: ["fake"]`); once its read ends the client hears
/// `_ai.localix/sessions/pending` with nothing left, and the next page is whole (site/content/docs/protocol.md
/// "The list").
pub(crate) fn session_list_partial_then_pending(daemon: &mut Daemon) -> Outcome {
    initialized(daemon)?;
    let first = daemon.request("session/list", &json!({}))?;
    let list = &first["result"]["_meta"]["ai.localix/list"];
    ensure(
        list["partial"] == true && list["pending"] == json!(["fake"]),
        || format!("not pending: {first}"),
    )?;
    let pending = daemon.notified("_ai.localix/sessions/pending")?;
    ensure(pending["pending"] == json!([]), || {
        format!("pending: {pending}")
    })?;
    let next = daemon.request("session/list", &json!({}))?;
    let list = &next["result"]["_meta"]["ai.localix/list"];
    ensure(list.get("partial").is_none(), || {
        format!("still partial: {next}")
    })
}

/// A session made and given a turn (a session made enters the list at its first turn) is listed
/// from memory, the same however often the list is asked once the harness was read, with the
/// daemon's id, its harness and its turn.
pub(crate) fn session_list_from_memory(daemon: &mut Daemon) -> Outcome {
    initialized(daemon)?;
    let cwd = work(daemon);
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    crate::reopen::turn(daemon, &made["result"]["sessionId"], "hi")?;
    daemon.request("session/list", &json!({}))?;
    daemon.notified("_ai.localix/sessions/pending")?;
    let listed = daemon.request("session/list", &json!({}))?;
    let again = daemon.request("session/list", &json!({}))?;
    ensure(listed["result"] == again["result"], || {
        format!("two lists differ: {listed} {again}")
    })?;
    let entry = &listed["result"]["sessions"][0];
    ensure(entry["sessionId"] == made["result"]["sessionId"], || {
        format!("not the session made: {listed}")
    })?;
    ensure(entry["_meta"]["ai.localix/turn"]["state"] == "idle", || {
        format!("turn: {entry}")
    })
}

/// `cwd` keeps the sessions in a folder and in the folders inside it, never a sibling that
/// shares its name's start (D87). Each session is given a turn, so it is listed.
pub(crate) fn session_list_cwd_filter(daemon: &mut Daemon) -> Outcome {
    initialized(daemon)?;
    let work = work(daemon);
    let (project, inside, sibling) = (
        format!("{work}/app"),
        format!("{work}/app/web"),
        format!("{work}/app-old"),
    );
    for folder in [&project, &inside, &sibling] {
        std::fs::create_dir_all(folder).map_err(|error| Failure(error.to_string()))?;
        let made = daemon.request("session/new", &json!({ "cwd": folder, "mcpServers": [] }))?;
        crate::reopen::turn(daemon, &made["result"]["sessionId"], "hi")?;
    }
    daemon.request("session/list", &json!({}))?;
    daemon.notified("_ai.localix/sessions/pending")?;
    let listed = daemon.request("session/list", &json!({ "cwd": project }))?;
    let sessions = listed["result"]["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut cwds: Vec<&str> = sessions
        .iter()
        .filter_map(|entry| entry["cwd"].as_str())
        .collect();
    cwds.sort_unstable();
    ensure(cwds == [project.as_str(), inside.as_str()], || {
        format!("cwd {project}: {listed}")
    })
}

/// A client that comes back asks `_ai.localix/sessions/since` with the cursor it held: the last
/// change of each session after it, and the list's cursor now; a cursor of another run is
/// `reset`. A session made is given by none until its first turn.
pub(crate) fn sessions_since_reconnect(daemon: &mut Daemon) -> Outcome {
    initialized(daemon)?;
    let first = daemon.request("session/list", &json!({}))?;
    let kept = first["result"]["_meta"]["ai.localix/list"]["cursor"].clone();
    daemon.notified("_ai.localix/sessions/pending")?;
    let cwd = work(daemon);
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let since = daemon.request("_ai.localix/sessions/since", &json!({ "cursor": kept }))?;
    ensure(since["result"]["changes"] == json!([]), || {
        format!("since, before a turn: {since}")
    })?;
    crate::reopen::turn(daemon, &made["result"]["sessionId"], "hi")?;
    let since = daemon.request("_ai.localix/sessions/since", &json!({ "cursor": kept }))?;
    let result = &since["result"];
    ensure(
        result["changes"].as_array().map(Vec::len) == Some(1)
            && result["changes"][0]["sessionId"] == made["result"]["sessionId"]
            && result["changes"][0]["cursor"] == result["cursor"],
        || format!("since: {since}"),
    )?;
    let foreign = json!({ "cursor": "AAAAAAAAAAAA:1" });
    let elsewhere = daemon.request("_ai.localix/sessions/since", &foreign)?;
    ensure(
        elsewhere["result"]["reset"] == true && elsewhere["result"]["changes"] == json!([]),
        || format!("not reset: {elsewhere}"),
    )
}

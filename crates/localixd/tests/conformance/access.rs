//! The access cases (site/content/docs/devices.md, AGENTS.md S1, S2, D4): a method refused for a device's
//! profile, an asked capability with nobody to ask, a folder outside the device's folders (as
//! written, or through a link), a relative folder and the daemon's own folder. The one client of a
//! case is `local` on stdio; `access.toml` (`prepare`) narrows it.

use localixd_conformance::{Daemon, Failure, Home, Outcome, ensure};
use serde_json::{Value, json};

fn initialize(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    daemon.request(
        "initialize",
        &json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": info }),
    )?;
    Ok(())
}

/// `session/new` in `cwd`, its error.
fn refused_new(daemon: &mut Daemon, cwd: &str) -> Result<Value, Failure> {
    initialize(daemon)?;
    let answer = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let error = answer["error"].clone();
    ensure(error.is_object(), || format!("not refused: {answer}"))?;
    Ok(error)
}

fn refusal(error: &Value, reason: &str, capability: &str) -> Outcome {
    ensure(
        error["code"] == -32003
            && error["data"]["reason"] == reason
            && error["data"]["capability"] == capability,
        || format!("not {reason} for {capability}: {error}"),
    )
}

/// A viewer may not start a session: `-32003`, `not-granted`, `sessions.start`.
pub(crate) fn access_viewer_refused(daemon: &mut Daemon) -> Outcome {
    let cwd = daemon.home().work().display().to_string();
    let error = refused_new(daemon, &cwd)?;
    refusal(&error, "not-granted", "sessions.start")
}

/// A grant that says to ask, with no other device that manages devices connected: refused at
/// once, `nobody-to-ask` (the asking device is never asked itself).
pub(crate) fn access_ask_nobody_refused(daemon: &mut Daemon) -> Outcome {
    let cwd = daemon.home().work().display().to_string();
    let error = refused_new(daemon, &cwd)?;
    refusal(&error, "nobody-to-ask", "sessions.start")
}

/// A device narrowed to the work folder may not start a session above it, however the path
/// is written (`<work>/..`).
pub(crate) fn access_folder_outside_refused(daemon: &mut Daemon) -> Outcome {
    let cwd = format!("{}/..", daemon.home().work().display());
    let error = refused_new(daemon, &cwd)?;
    refusal(&error, "not-granted", "sessions.start")
}

/// A relative folder is `-32602`, before any harness hears of it (S2).
pub(crate) fn access_relative_folder_refused(daemon: &mut Daemon) -> Outcome {
    let error = refused_new(daemon, "relative/folder")?;
    ensure(error["code"] == -32602, || format!("not -32602: {error}"))
}

/// A link inside the device's folder that points outside it (here at `/`) is no way out: the
/// folder is decided by its real path (S2).
pub(crate) fn access_link_outside_refused(daemon: &mut Daemon) -> Outcome {
    let cwd = format!("{}/out", daemon.home().work().display());
    let error = refused_new(daemon, &cwd)?;
    refusal(&error, "not-granted", "sessions.start")
}

/// No session starts in the daemon's own folder, whatever the grant.
pub(crate) fn access_own_folder_refused(daemon: &mut Daemon) -> Outcome {
    let home = daemon.home().path().display().to_string();
    let error = refused_new(daemon, &home)?;
    ensure(error["code"] == -32602, || format!("not -32602: {error}"))
}

/// `access.toml` changed under a connected client: it is told its device's whole new grant
/// (`_ai.localix/access/changed`), and what it asks next is gated by that grant (S1). The file is
/// written again until the daemon's watch, armed at its start, has heard it.
pub(crate) fn access_changed_told(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let file = daemon.home().path().join("access.toml");
    let mut told = None;
    for _ in 0..20 {
        std::fs::write(&file, "[devices.local]\nprofile = \"viewer\"\n")
            .map_err(|error| Failure(format!("access.toml: {error}")))?;
        told = daemon.notified_within(
            "_ai.localix/access/changed",
            std::time::Duration::from_millis(500),
        )?;
        if told.is_some() {
            break;
        }
    }
    let told = told.ok_or_else(|| Failure("never told the new grant".into()))?;
    ensure(
        told["access"]["device"] == "local"
            && told["access"]["decisions"]["sessions.start"] == "deny",
        || format!("not the viewer's grant: {told}"),
    )?;
    let cwd = daemon.home().work().display().to_string();
    let answer = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    refusal(&answer["error"], "not-granted", "sessions.start")
}

/// What a case writes into the daemon's folder before it starts.
pub(crate) fn prepare(case: &str, home: &Home) -> Outcome {
    let work = home.work().display().to_string();
    let access = match case {
        "access_viewer_refused" => "[devices.local]\nprofile = \"viewer\"\n".to_owned(),
        "access_ask_nobody_refused" => {
            "[devices.local]\nprofile = \"owner\"\nask = [\"sessions.start\"]\n".to_owned()
        }
        "access_folder_outside_refused" => {
            format!("[devices.local]\nprofile = \"chat\"\nfolders = [\"{work}\"]\n")
        }
        "access_link_outside_refused" => {
            std::os::unix::fs::symlink("/", home.work().join("out"))
                .map_err(|error| Failure(format!("the link: {error}")))?;
            format!("[devices.local]\nprofile = \"chat\"\nfolders = [\"{work}\"]\n")
        }
        _ => return Ok(()),
    };
    std::fs::write(home.path().join("access.toml"), access)
        .map_err(|error| Failure(format!("access.toml: {error}")))
}

/// What of an access case's trace is a temporary folder or a random id, renamed by first
/// appearance; and what is noise (a moment, a cursor's epoch).
pub(crate) fn shape(case: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match case {
        "access_viewer_refused"
        | "access_ask_nobody_refused"
        | "access_relative_folder_refused"
        | "access_changed_told" => (&[], &["/params/cwd"]),
        // The work folder, as the grant says it at `initialize` (its real path).
        "access_folder_outside_refused" | "access_link_outside_refused" => (
            &[],
            &[
                "/result/_meta/ai.localix~1daemon/access/folders/0",
                "/params/cwd",
            ],
        ),
        "access_own_folder_refused" => (&[], &["/params/cwd", "/error/data/folder"]),
        _ => (&[], &[]),
    }
}

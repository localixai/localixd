//! The cases of the daemon's own methods on this machine (site/content/docs/protocol.md "Methods of the
//! extension"; Bun `daemon-files.test.ts`, `daemon-git.test.ts`, `daemon-ext-more.test.ts`,
//! `daemon-ext.test.ts`): a folder's files listed, read, written, made, moved, deleted, searched
//! and watched; a repository read and changed, each refusal with its kind; the machine's facts;
//! every harness with its state. Each works in the case's own work folder, by its real path.

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// The work folder by its real path, as a root names it.
fn root(daemon: &Daemon) -> Result<String, Failure> {
    let real = std::fs::canonicalize(daemon.home().work())
        .map_err(|error| Failure(format!("the work folder: {error}")))?;
    Ok(real.display().to_string())
}

/// The error code of an answer, or 0 for a result.
fn code(answer: &Value) -> i64 {
    answer["error"]["code"].as_i64().unwrap_or(0)
}

fn result(answer: &Value) -> Result<Value, Failure> {
    ensure(answer.get("result").is_some(), || {
        format!("refused: {answer}")
    })?;
    Ok(answer["result"].clone())
}

/// Write, list and read in a folder; a stale write is a conflict; a path out of the root and a
/// relative root are refused.
pub(crate) fn files_write_list_read(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    let write = json!({ "root": root, "path": "src/a.ts", "text": "one", "base": null });
    let made = result(&daemon.request("_ai.localix/files/write", &write)?)?;
    let listed = result(&daemon.request("_ai.localix/files/list", &json!({ "root": root }))?)?;
    ensure(listed["entries"][0]["name"] == "src", || {
        format!("{listed}")
    })?;
    let read = json!({ "root": root, "path": "src/a.ts" });
    let read = result(&daemon.request("_ai.localix/files/read", &read)?)?;
    ensure(
        read["text"] == "one" && read["hash"] == made["hash"],
        || format!("{read}"),
    )?;
    let stale = json!({ "root": root, "path": "src/a.ts", "text": "two", "base": null });
    let stale = daemon.request("_ai.localix/files/write", &stale)?;
    ensure(code(&stale) == -32010, || {
        format!("not a conflict: {stale}")
    })?;
    let relative = daemon.request("_ai.localix/files/list", &json!({ "root": "relative" }))?;
    ensure(code(&relative) == -32602, || format!("{relative}"))
}

/// Made, moved, deleted and searched; each refusal says its kind.
pub(crate) fn files_made_moved_deleted(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    let call = |daemon: &mut Daemon, method: &str, params: Value| {
        daemon.request(&format!("_ai.localix/files/{method}"), &params)
    };
    result(&call(
        daemon,
        "mkdir",
        json!({ "root": root, "path": "src/lib" }),
    )?)?;
    std::fs::write(Path::new(&root).join("src/lib/util.ts"), "")
        .map_err(|error| Failure(format!("util.ts: {error}")))?;
    let moved = json!({ "root": root, "from": "src/lib/util.ts", "to": "src/util.ts" });
    result(&call(daemon, "rename", moved)?)?;
    let exists = call(daemon, "mkdir", json!({ "root": root, "path": "src" }))?;
    ensure(exists["error"]["data"]["kind"] == "exists", || {
        format!("{exists}")
    })?;
    let full = call(daemon, "delete", json!({ "root": root, "path": "src" }))?;
    ensure(full["error"]["data"]["kind"] == "not-empty", || {
        format!("{full}")
    })?;
    let found = result(&call(
        daemon,
        "search",
        json!({ "root": root, "query": "util" }),
    )?)?;
    ensure(found["matches"][0]["path"] == "src/util.ts", || {
        format!("{found}")
    })?;
    let gone = json!({ "root": root, "path": "src", "recursive": true });
    result(&call(daemon, "delete", gone)?)?;
    ensure(!Path::new(&root).join("src").exists(), || {
        "src is still there".to_owned()
    })
}

/// A viewer narrowed to the work folder reads but may not write, nor read elsewhere.
pub(crate) fn files_viewer_reads_only(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    result(&daemon.request("_ai.localix/files/list", &json!({ "root": root }))?)?;
    let write = json!({ "root": root, "path": "x", "text": "", "base": null });
    let write = daemon.request("_ai.localix/files/write", &write)?;
    ensure(code(&write) == -32003, || format!("{write}"))?;
    let elsewhere = daemon.request("_ai.localix/files/list", &json!({ "root": "/" }))?;
    ensure(code(&elsewhere) == -32003, || format!("{elsewhere}"))
}

/// How many writes a watch case makes before it fails, and how long it waits on each: the
/// machine's watch arms within milliseconds, so the first try is the one heard on a quiet machine.
const WATCH_TRIES: u32 = 10;
const WATCH_HEARD_WITHIN: std::time::Duration = std::time::Duration::from_secs(1);

/// A watching client is told which folders changed.
pub(crate) fn files_watch_told(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    result(&daemon.request("_ai.localix/files/watch", &json!({ "root": root }))?)?;
    // The machine's watch may be armed a moment after the answer, and a change before it is not
    // heard: each try writes a new file and waits for the notification, which folds them all.
    let mut changed = None;
    for tried in 0..WATCH_TRIES {
        std::fs::write(
            Path::new(&root).join(format!("made-outside-{tried}.txt")),
            "x",
        )
        .map_err(|error| Failure(format!("the write: {error}")))?;
        changed = daemon.notified_within("_ai.localix/files/changed", WATCH_HEARD_WITHIN)?;
        if changed.is_some() {
            break;
        }
    }
    let changed = changed.ok_or_else(|| Failure("no files/changed for a watched root".into()))?;
    ensure(
        changed["dirs"] == json!([""]) && changed["git"] == false,
        || format!("{changed}"),
    )
}

/// Runs git in the work folder as the person would, with an identity and no hooks or signing.
fn git(root: &str, args: &[&str]) -> Outcome {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .map_err(|error| Failure(format!("git: {error}")))?;
    ensure(status.success(), || format!("git {args:?} failed"))
}

fn repository(root: &str) -> Outcome {
    git(root, &["init", "-q", "-b", "main"])?;
    for (key, value) in [
        ("user.name", "Test Person"),
        ("user.email", "test@example.com"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(root, &["config", key, value])?;
    }
    Ok(())
}

/// A repository read and changed through the daemon; refusals carry their kind.
pub(crate) fn git_read_and_changed(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    repository(&root)?;
    let call = |daemon: &mut Daemon, method: &str, params: Value| {
        daemon.request(&format!("_ai.localix/git/{method}"), &params)
    };
    let status = result(&call(daemon, "status", json!({ "root": root }))?)?;
    ensure(
        status["branch"] == "main" && status["files"] == json!([]),
        || format!("{status}"),
    )?;
    let nothing = call(
        daemon,
        "commit",
        json!({ "root": root, "message": "nothing" }),
    )?;
    ensure(nothing["error"]["data"]["kind"] == "nothing-staged", || {
        format!("{nothing}")
    })?;
    std::fs::write(PathBuf::from(&root).join("new.txt"), "hello\n")
        .map_err(|error| Failure(format!("new.txt: {error}")))?;
    let status = result(&call(daemon, "status", json!({ "root": root }))?)?;
    ensure(status["files"][0]["index"] == "untracked", || {
        format!("{status}")
    })?;
    let diff = result(&call(
        daemon,
        "diff",
        json!({ "root": root, "path": "new.txt" }),
    )?)?;
    ensure(
        diff["diff"]
            .as_str()
            .is_some_and(|diff| diff.contains("+hello")),
        || format!("{diff}"),
    )?;
    result(&call(
        daemon,
        "stage",
        json!({ "root": root, "paths": ["new.txt"] }),
    )?)?;
    let made = result(&call(
        daemon,
        "commit",
        json!({ "root": root, "message": "first" }),
    )?)?;
    let log = result(&call(daemon, "log", json!({ "root": root }))?)?;
    ensure(log["commits"][0]["hash"] == made["commit"], || {
        format!("{log}")
    })?;
    let branches = result(&call(daemon, "branches", json!({ "root": root }))?)?;
    ensure(branches["current"] == "main", || format!("{branches}"))?;
    let unknown = call(
        daemon,
        "checkout",
        json!({ "root": root, "branch": "nope" }),
    )?;
    ensure(unknown["error"]["data"]["kind"] == "unknown-branch", || {
        format!("{unknown}")
    })
}

/// Params the contract refuses (a path out of the root, a branch that reads as an option):
/// `-32602`, with what was wrong in the shape the Bun daemon's parser gives (zod's `format()`).
pub(crate) fn params_refused_by_the_contract(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    let escape = json!({ "root": root, "path": "../etc/passwd" });
    let escape = daemon.request("_ai.localix/files/read", &escape)?;
    ensure(code(&escape) == -32602, || format!("{escape}"))?;
    let out = json!({ "root": root, "from": "src", "to": "../x" });
    let out = daemon.request("_ai.localix/files/rename", &out)?;
    ensure(code(&out) == -32602, || format!("{out}"))?;
    let option = json!({ "root": root, "branch": "--orphan" });
    let option = daemon.request("_ai.localix/git/checkout", &option)?;
    ensure(code(&option) == -32602, || format!("{option}"))
}

/// A device without `files.read` may not read the repository.
pub(crate) fn git_approver_refused(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let root = root(daemon)?;
    let status = daemon.request("_ai.localix/git/status", &json!({ "root": root }))?;
    ensure(code(&status) == -32003, || format!("{status}"))
}

/// The machine, the daemon's version and uptime; every harness with its state.
pub(crate) fn machine_info_and_harnesses(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let info = result(&daemon.request("_ai.localix/machine/info", &json!({}))?)?;
    ensure(info["cpus"].as_u64().is_some_and(|cpus| cpus > 0), || {
        format!("{info}")
    })?;
    ensure(info["daemon"]["uptimeSeconds"].is_u64(), || {
        format!("{info}")
    })?;
    let listed = result(&daemon.request("_ai.localix/harnesses/list", &json!({}))?)?;
    ensure(listed["harnesses"][0]["id"] == "fake", || {
        format!("{listed}")
    })
}

/// What a case writes into the daemon's folder before it starts.
pub(crate) fn prepare(case: &str, home: &Home) -> Outcome {
    let work = std::fs::canonicalize(home.work())
        .map_err(|error| Failure(format!("the work folder: {error}")))?;
    let access = match case {
        "files_viewer_reads_only" => format!(
            "[devices.local]\nprofile = \"viewer\"\nfolders = [\"{}\"]\n",
            work.display()
        ),
        "git_approver_refused" => "[devices.local]\nprofile = \"approver\"\n".to_owned(),
        _ => return Ok(()),
    };
    std::fs::write(home.path().join("access.toml"), access)
        .map_err(|error| Failure(format!("access.toml: {error}")))
}

/// What of these cases' traces is noise (a moment, a machine's own facts, which differ between
/// the machine a trace was recorded on and the one that runs it) and what is an id (the work
/// folder, a commit's hash).
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    let roots: &[&str] = &[
        "/params/root",
        "/result/_meta/ai.localix~1daemon/access/folders/0",
    ];
    Some(match case {
        "files_write_list_read" | "files_made_moved_deleted" | "files_viewer_reads_only" => {
            (&["/result/entries/0/modified", "/result/modified"], roots)
        }
        "files_watch_told" | "git_approver_refused" => (&[], roots),
        // A -32602's data is diagnostics, not contract: zod's tree in Bun, serde's text in Rust.
        "params_refused_by_the_contract" => (&["/error/data"], roots),
        "git_read_and_changed" => (
            &["/result/commits/0/date"],
            &[
                "/params/root",
                "/result/commit",
                "/result/head",
                "/result/commits/0/hash",
                "/result/branches/0/head",
            ],
        ),
        "machine_info_and_harnesses" => (
            &[
                "/result/os",
                "/result/osName",
                "/result/kernel",
                "/result/arch",
                "/result/name",
                "/result/hostname",
                "/result/cpus",
                "/result/memory",
                "/result/daemon/startedAt",
                "/result/daemon/uptimeSeconds",
            ],
            &[],
        ),
        _ => return None,
    })
}

//! `localixd harnesses [--json]` and `localixd harness check <id>` print what is recorded in
//! `harnesses/traces/` (recorded from the Bun daemon), with the same exit codes (V3): the
//! folder's path and the fake agent's are written as `<home>` and `<fake-agent>`, a check's
//! timings as `0`. The harnesses: the test kit's fake agent, one whose command is missing, and
//! one that answers `initialize` in ACP v3, a version the daemon does not speak
//! (site/content/docs/versions.md "How a version is chosen", D3).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::path::Path;
use std::time::Duration;

use localixd_conformance::{Failure, Home, fake_agent, golden};
use serde_json::Value;
use tokio::process::Command;

/// Far longer than any of these commands takes: a failure is a hang, never a slow machine.
const WITHIN: Duration = Duration::from_secs(60);

/// An agent of ACP v3, which no daemon speaks: whatever id `initialize` came with, answered
/// naming version 3; then it waits for its input to close.
const V3_AGENT: &str = r#"read line; id=$(printf '%s' "$line" | sed -E 's/.*"id":("[^"]*"|[0-9]+).*/\1/'); printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":3,"agentCapabilities":{},"authMethods":[]}}\n' "$id"; cat >/dev/null"#;

/// A folder with the fake agent (the default), a missing one and one of ACP v3.
fn home() -> Home {
    let home = Home::new();
    let fake = serde_json::to_string(&fake_agent().display().to_string()).unwrap();
    let v3 = serde_json::to_string(V3_AGENT).unwrap();
    let harnesses = format!(
        "default = \"fake\"\n\n\
         [[harness]]\nid = \"fake\"\nname = \"Fake\"\ndescription = \"The test kit's agent\"\n\
         argv = [{fake}]\n\n\
         [[harness]]\nid = \"absent\"\nname = \"Absent agent\"\nargv = [\"localixd-test-absent\"]\n\
         requires = [{{ command = \"localixd-test-absent\", install = \"npm i -g nothing\" }}]\n\n\
         [[harness]]\nid = \"old\"\nname = \"Old\"\nargv = [\"sh\", \"-c\", {v3}]\n"
    );
    std::fs::write(home.path().join("harnesses.toml"), harnesses).unwrap();
    home
}

/// What one run printed, and how it ended.
#[derive(Debug, PartialEq, Eq)]
struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

/// `localixd <args>` on `home`, run to its end.
async fn ran(home: &Home, args: &[&str]) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_localixd"));
    command
        .args(args)
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "warn")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .kill_on_drop(true);
    let output = tokio::time::timeout(WITHIN, command.output())
        .await
        .unwrap()
        .unwrap();
    Ran {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

/// What `text` says without what differs between runs: the folder, the fake agent's path, and a
/// check's timings.
fn steady(text: &str, home: &Home) -> String {
    let real = std::fs::canonicalize(home.path()).unwrap();
    let mut text = text
        .replace(&real.display().to_string(), "<home>")
        .replace(&home.path().display().to_string(), "<home>")
        .replace(&fake_agent().display().to_string(), "<fake-agent>");
    for timed in ["\"startMs\": ", "\"newSessionMs\": "] {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find(timed) {
            let (before, after) = rest.split_at(at + timed.len());
            out.push_str(before);
            out.push('0');
            rest = after.trim_start_matches(|one: char| one.is_ascii_digit());
        }
        out.push_str(rest);
        text = out;
    }
    text
}

/// Runs `args` on `home` and holds what it printed to `harnesses/traces/<case>.jsonl`;
/// `LOCALIXD_CONFORMANCE_RECORD=1` rewrites it, for an intended change of the contract only.
async fn recorded(case: &str, home: &Home, args: &[&str]) -> Ran {
    let ran = ran(home, args).await;
    let line = serde_json::json!({
        "code": ran.code,
        "stdout": steady(&ran.stdout, home),
        "stderr": steady(&ran.stderr, home),
    });
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/harnesses"));
    if let Err(Failure(why)) = golden::check(root, case, &format!("{line}\n")) {
        panic!("{why}");
    }
    ran
}

#[tokio::test]
async fn harnesses_prints_each_line_as_recorded() {
    let home = home();
    let rust = recorded("harnesses", &home, &["harnesses"]).await;
    assert_eq!(rust.code, 0);
    assert!(rust.stdout.starts_with("* fake "), "{}", rust.stdout);
    assert!(
        rust.stdout.contains("needs localixd-test-absent"),
        "{}",
        rust.stdout
    );
}

#[tokio::test]
async fn harnesses_json_is_the_recorded_byte_for_byte() {
    let home = home();
    let rust = recorded("harnesses_json", &home, &["harnesses", "--json"]).await;
    let listed: Value = serde_json::from_str(&rust.stdout).unwrap();
    assert_eq!(listed[0]["state"]["kind"], "ready");
    assert_eq!(
        listed[1]["state"],
        serde_json::json!({ "kind": "missing", "command": "localixd-test-absent" })
    );
}

#[tokio::test]
async fn check_of_a_harness_that_runs_says_what_it_said_and_how_fast() {
    let home = home();
    let rust = recorded("check_fake", &home, &["harness", "check", "fake"]).await;
    assert_eq!(rust.code, 0, "{rust:?}");
    let report: Value = serde_json::from_str(&rust.stdout).unwrap();
    for timed in ["startMs", "newSessionMs"] {
        assert!(report[timed].is_u64(), "{timed}");
    }
    assert!(top_keys(&rust.stdout).len() > 2, "{}", rust.stdout);
}

#[tokio::test]
async fn check_of_a_harness_whose_command_is_missing_fails_with_its_state() {
    let home = home();
    let rust = recorded("check_absent", &home, &["harness", "check", "absent"]).await;
    assert_eq!(rust.code, 1);
}

#[tokio::test]
async fn check_of_a_harness_of_another_version_says_which() {
    let home = home();
    let rust = recorded("check_old", &home, &["harness", "check", "old"]).await;
    assert_eq!(rust.code, 1);
    let report: Value = serde_json::from_str(&rust.stdout).unwrap();
    assert_eq!(
        report["state"],
        serde_json::json!({ "kind": "unsupported", "protocol": 3 })
    );
    assert_eq!(
        report["error"],
        "Old did not start: Old speaks ACP v3; localixd speaks v1 and v2"
    );
}

#[tokio::test]
async fn check_of_no_such_harness_is_a_usage_error() {
    let home = home();
    let rust = recorded("check_nobody", &home, &["harness", "check", "nobody"]).await;
    assert_eq!(rust.code, 2);
    assert_eq!(
        rust.stderr,
        "no agent nobody; localixd harnesses lists them\n"
    );
}

/// The keys of a report's top level, in the order they were written.
fn top_keys(report: &str) -> Vec<&str> {
    report
        .lines()
        .filter_map(|line| {
            line.strip_prefix("  \"")?
                .split_once('"')
                .map(|(key, _)| key)
        })
        .collect()
}

//! The command line's conformance (V3): every command, option, help, usage error and exit code,
//! held byte for byte. Each case (`cli/cases.rs`) runs its command lines one after another on a
//! fresh folder and must give its trace (`cli/traces/<case>.jsonl`, recorded from the Bun daemon:
//! the contract). `LOCALIXD_CONFORMANCE_RECORD=1 cargo test -p localixd --test cli` rewrites
//! the traces from this daemon, for an intended change of the contract only. What differs from
//! run to run (the folder, a token, a moment of now) is renamed before they are compared.
//! `licenses` is checked on its own below: what it prints is this daemon's notices.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::string_slice,
    reason = "test code: a broken fixture is the test's failure; the renamings slice at ASCII marks"
)]

#[path = "cli/cases.rs"]
mod cases;

use std::path::Path;
use std::process::Command;

use localixd_conformance::golden;
use serde::{Deserialize, Serialize};

use cases::{CASES, Case};

/// One command line and what it gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    args: Vec<String>,
    code: i32,
    stdout: String,
    stderr: String,
}

/// A token, `lxd_` and 43 URL-safe base64 characters, renamed `<token>`.
fn tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("lxd_") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 4..];
        let len = tail
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'-' || *byte == b'_')
            .count();
        if len == 43 {
            out.push_str("<token>");
            rest = &tail[len..];
        } else {
            out.push_str("lxd_");
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// A moment of this run (`20YY-MM-DDTHH:MM:SS.mmmZ`, not one of the fixtures' 2025 ones),
/// renamed `<now>`.
fn moments(text: &str) -> String {
    const SHAPE: &[u8] = b"dddd-dd-ddTdd:dd:dd.dddZ";
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < bytes.len() {
        let fits = bytes.get(at..at + SHAPE.len()).is_some_and(|window| {
            window.iter().zip(SHAPE).all(|(byte, shape)| match shape {
                b'd' => byte.is_ascii_digit(),
                other => byte == other,
            })
        });
        if fits && !text[at..].starts_with("2025-") {
            out.push_str("<now>");
            at += SHAPE.len();
        } else {
            let ch = text[at..].chars().next().unwrap();
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    out
}

fn normal(text: &str, home: &Path) -> String {
    moments(&tokens(
        &text.replace(&home.display().to_string(), "<home>"),
    ))
}

/// The case's steps on a fresh folder.
fn run(case: &Case) -> Vec<Step> {
    let made = tempfile::tempdir().unwrap();
    let home = made.path().canonicalize().unwrap();
    (case.setup)(&home);
    let mut steps = Vec::with_capacity(case.steps.len());
    for args in case.steps {
        let output = Command::new(env!("CARGO_BIN_EXE_localixd"))
            .args(*args)
            .current_dir(&home)
            .env("LOCALIXD_HOME", &home)
            .env("HOME", &home)
            .env("LOCALIXD_LOG", "warn")
            .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
            .env_remove("LOCALIXD_SERVICE")
            .output()
            .unwrap();
        steps.push(Step {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            code: output.status.code().unwrap(),
            stdout: normal(&String::from_utf8(output.stdout).unwrap(), &home),
            stderr: normal(&String::from_utf8(output.stderr).unwrap(), &home),
        });
    }
    steps
}

fn trace_path(case: &Case) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cli/traces")
        .join(format!("{}.jsonl", case.name))
}

fn recorded(case: &Case) -> Vec<Step> {
    let path = trace_path(case);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{}: no trace at {}; LOCALIXD_CONFORMANCE_RECORD=1 records one, for an intended change of the contract only",
            case.name,
            path.display()
        )
    });
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The first step where `got` is not the trace, both sides shown.
fn same(case: &Case, got: &[Step], want: &[Step]) {
    assert_eq!(got.len(), want.len(), "{}: the number of steps", case.name);
    for (got, want) in got.iter().zip(want) {
        assert_eq!(got, want, "{}: {:?}", case.name, want.args);
    }
}

fn check(name: &str) {
    let case = CASES.iter().find(|case| case.name == name).unwrap();
    let steps = run(case);
    if golden::recording() {
        let mut text = String::new();
        for step in &steps {
            text.push_str(&serde_json::to_string(step).unwrap());
            text.push('\n');
        }
        std::fs::create_dir_all(trace_path(case).parent().unwrap()).unwrap();
        std::fs::write(trace_path(case), text).unwrap();
    }
    same(case, &steps, &recorded(case));
}

#[test]
fn cli_help() {
    check("cli_help");
}

#[test]
fn cli_version_and_usage() {
    check("cli_version_and_usage");
}

#[test]
fn cli_devices() {
    check("cli_devices");
}

#[test]
fn cli_devices_log() {
    check("cli_devices_log");
}

#[test]
fn cli_link_unlinked() {
    check("cli_link_unlinked");
}

#[test]
fn every_case_has_its_test() {
    let source = include_str!("cli.rs");
    for case in CASES {
        assert!(
            source.contains(&format!("check(\"{}\")", case.name)),
            "{}",
            case.name
        );
    }
}

/// `licenses` prints the notices the daemon holds, and a line of `access.log` that is no entry is
/// skipped (where the Bun daemon stopped).
#[test]
fn licenses_and_a_broken_log_line() {
    let case = Case {
        name: "licenses_and_log",
        setup: |home| {
            std::fs::write(
                home.join("access.log"),
                "5\n{\"event\":\"x\"}\n{\"at\":\"2025-01-01T00:00:00.000Z\",\"event\":\"connect\",\"device\":\"a\",\"via\":\"link\"}\n",
            )
            .unwrap();
        },
        steps: &[&["licenses"] as &[&str], &["devices", "log"]],
    };
    let steps = run(&case);
    assert_eq!(steps[0].code, 0);
    assert!(
        steps[0].stdout.contains("Apache License 2.0"),
        "{:?}",
        steps[0]
    );
    assert_eq!(
        steps[1].stdout,
        "2025-01-01T00:00:00.000Z connect  {\"device\":\"a\",\"via\":\"link\"}\n"
    );
    assert_eq!(steps[1].code, 0);
}

//! The test kit's harness binaries, `fake-agent` (the scripted fake ACP v2 agent) and
//! `fault-agent` (the one that misbehaves), as a daemon under test starts them. A test of
//! another package cannot name another package's binaries, so they are built once per test
//! process by the cargo that builds the tests, in the same profile and target folder: a no-op
//! when they are fresh, and never a stale binary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// `fake-agent`, built.
///
/// # Panics
/// When it cannot be built: no run can start without it.
#[must_use]
pub fn fake_agent() -> &'static Path {
    binary("fake-agent")
}

/// `fault-agent`, built.
///
/// # Panics
/// When it cannot be built.
#[must_use]
pub fn fault_agent() -> &'static Path {
    binary("fault-agent")
}

fn binary(name: &str) -> &'static Path {
    static BUILT: OnceLock<BTreeMap<String, PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(build)
        .get(name)
        .unwrap_or_else(|| panic!("cargo built no {name}"))
}

/// Builds the test kit's binaries and gives each one's path, as cargo reports it.
fn build() -> BTreeMap<String, PathBuf> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| env!("CARGO").into());
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let mut command = Command::new(cargo);
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(manifest)
        .args([
            "-p",
            "localixd-testkit",
            "--bins",
            "--quiet",
            "--message-format=json-render-diagnostics",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if !cfg!(debug_assertions) {
        command.arg("--release");
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "cargo build -p localixd-testkit --bins failed"
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter_map(|message| {
            let name = message["target"]["name"].as_str()?.to_owned();
            let path = PathBuf::from(message["executable"].as_str()?);
            Some((name, path))
        })
        .collect()
}

//! A build installed (the Bun daemon's `install.test.ts`), against a server on this machine: a
//! tar.gz, a zip and a raw binary, and the same version again; the refusals are `refused.rs`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use localixd::install::{Limits, install_binary};
use localixd_http::Client;
use localixd_registry::definition::{BinaryPlan, InstallPlan, definition_for};
use localixd_registry::{Platform, parse_entry};
use serde_json::json;

use super::server::serve;
use super::tar::{Member, sha256, tar_gz};

pub(crate) const SCRIPT: &str = "#!/bin/sh\necho installed-agent \"$@\"\n";

pub(crate) struct Scratch {
    pub(crate) folder: tempfile::TempDir,
}

impl Scratch {
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }
    pub(crate) fn root(&self) -> PathBuf {
        self.folder.path().join("agents")
    }
    pub(crate) fn outside(&self) -> PathBuf {
        self.folder.path().join("outside")
    }
    /// Everything under the install root: nothing at all after a refusal.
    pub(crate) fn left_behind(&self) -> Vec<PathBuf> {
        let mut left = Vec::new();
        let mut folders = vec![self.root()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                left.push(entry.path());
                if entry.path().is_dir() {
                    folders.push(entry.path());
                }
            }
        }
        left
    }
}

/// The plan for a build of `bytes`, `change` over its target; its archive then pointed at
/// `base` (the registry takes https only; the adapter takes this machine too).
pub(crate) fn plan_for(
    scratch: &Scratch,
    bytes: &[u8],
    change: &serde_json::Value,
    base: &str,
) -> BinaryPlan {
    let mut target = json!({ "archive": "https://example.com/agent.tar.gz", "cmd": "./bin/agent", "args": ["acp"], "sha256": sha256(bytes) });
    for (key, value) in change.as_object().unwrap() {
        target[key] = value.clone();
    }
    let raw = json!({ "id": "example-agent", "name": "Example Agent", "version": "1.2.3", "description": "d", "distribution": { "binary": { "linux-x86_64": target } } });
    let entry = parse_entry(&raw).unwrap();
    let InstallPlan::Binary(mut plan) = definition_for(
        &entry,
        Some(Platform::LinuxX86_64),
        &scratch.root().to_string_lossy(),
    )
    .unwrap() else {
        panic!("not a build");
    };
    let path = plan
        .target
        .archive
        .trim_start_matches("https://example.com")
        .to_owned();
    plan.target.archive = format!("{base}{path}");
    *plan
}

pub(crate) fn good() -> Vec<Member> {
    vec![
        Member::Dir("bin/"),
        Member::File("bin/agent".to_owned(), SCRIPT, 0o644),
    ]
}

pub(crate) fn env() -> BTreeMap<String, String> {
    [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into()
}

pub(crate) async fn install(plan: &BinaryPlan, limits: Limits) -> Result<Vec<String>, String> {
    let definition = install_binary(
        plan,
        &Client::new(std::time::Duration::from_secs(30)),
        limits,
        &env(),
        &localixd::progress::Progress::none(),
    )
    .await
    .map_err(|error| error.to_string())?;
    Ok(definition
        .argv
        .args()
        .iter()
        .map(|arg| arg.as_str().to_owned())
        .collect())
}

/// What the installed command prints, started as the daemon starts one (`localixd_process`):
/// on Linux a build written a moment ago can be busy while other tests start processes, and the
/// adapter tries such a start again.
pub(crate) async fn ran(argv: &[String]) -> String {
    let program = localixd_process::Program::new(&argv[0]).args(&argv[1..]);
    let output = localixd_process::run(&localixd_process::Run::new(program))
        .await
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

pub(crate) fn routes(path: &str, bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    [(path.to_owned(), bytes.to_vec())].into()
}

#[tokio::test(flavor = "multi_thread")]
async fn unpacks_a_verified_tar_gz_and_makes_its_command_executable_at_an_absolute_path() {
    let scratch = Scratch::new();
    let bytes = tar_gz(&good());
    let server = serve(routes("/agent.tar.gz", &bytes)).await;
    let argv = install(
        &plan_for(&scratch, &bytes, &json!({}), &server.base),
        Limits::default(),
    )
    .await
    .unwrap();
    let command = scratch.root().join("example-agent/1.2.3/bin/agent");
    assert_eq!(
        argv,
        vec![command.to_string_lossy().into_owned(), "acp".to_owned()]
    );
    assert_eq!(server.asked(), 1);
    assert_eq!(ran(&argv).await, "installed-agent acp\n");
    let versions: Vec<_> = std::fs::read_dir(scratch.root().join("example-agent"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(versions, vec!["1.2.3"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn replaces_the_same_version_when_installed_again() {
    let scratch = Scratch::new();
    let bytes = tar_gz(&good());
    let server = serve(routes("/agent.tar.gz", &bytes)).await;
    let plan = plan_for(&scratch, &bytes, &json!({}), &server.base);
    install(&plan, Limits::default()).await.unwrap();
    let stale = scratch.root().join("example-agent/1.2.3/stale");
    std::fs::write(&stale, "x").unwrap();
    install(&plan, Limits::default()).await.unwrap();
    assert!(!stale.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_a_raw_binary_as_its_command() {
    let scratch = Scratch::new();
    let server = serve(routes("/download/agent-linux", SCRIPT.as_bytes())).await;
    let change = json!({ "archive": "https://example.com/download/agent-linux", "cmd": "./agent" });
    let argv = install(
        &plan_for(&scratch, SCRIPT.as_bytes(), &change, &server.base),
        Limits::default(),
    )
    .await
    .unwrap();
    assert_eq!(ran(&argv).await, "installed-agent acp\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn unpacks_a_zip() {
    if std::process::Command::new("zip")
        .arg("-v")
        .output()
        .is_err()
    {
        // The product unpacks a zip with the system's `unzip`; with no `zip` to make one, this cannot run.
        return;
    }
    let scratch = Scratch::new();
    let made = scratch.folder.path().join("made");
    std::fs::create_dir_all(made.join("bin")).unwrap();
    std::fs::write(made.join("bin/agent"), SCRIPT).unwrap();
    std::process::Command::new("zip")
        .args(["-q", "-r", "../agent.zip", "bin"])
        .current_dir(&made)
        .status()
        .unwrap();
    let bytes = std::fs::read(scratch.folder.path().join("agent.zip")).unwrap();
    let server = serve(routes("/agent.zip", &bytes)).await;
    let change = json!({ "archive": "https://example.com/agent.zip" });
    let argv = install(
        &plan_for(&scratch, &bytes, &change, &server.base),
        Limits::default(),
    )
    .await
    .unwrap();
    assert_eq!(ran(&argv).await, "installed-agent acp\n");
}

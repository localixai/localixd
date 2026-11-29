//! `_ai.localix/git/status` through the shell's driver, with its budget (V7,
//! test-criterion-bench): a call slower than its budget fails `cargo bench -p localixd --bench
//! git` (the gate is `localixd-bench`'s).
//!
//! The repository is a temporary one with 1,000 committed files under nested folders, of which
//! 600 are changed in the work tree and 400 new files sit beside them untracked: about a thousand
//! changes, as a large refactor leaves. The daemon's own folder is elsewhere, as it is on most
//! machines, so the call runs what the daemon runs: `rev-parse --show-toplevel` (is the hidden
//! folder in this repository?), then `status --porcelain=v2 -z`, each a process of the person's
//! own git through `localixd-process`, and the parse.
//!
//! - `status, 1000 changed files`: 60 ms. The Git panel reads a status when it opens and after
//!   every settled change of the folder, and a person waits on it: it should show within a few
//!   frames of a click. Two process starts and git's own walk of the tree are most of it; the
//!   parse is under a millisecond (`crates/git/benches/git.rs`).
//!
//! Measured when the budget was set (2026-11-28, Apple silicon laptop, `cargo bench`): a median
//! of 24.7 ms (criterion's estimate 27.2 to 31.2 ms).

use std::collections::BTreeMap;
use std::error::Error;
use std::hint::black_box;
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use localixd::git::GitShell;
use localixd_bench::Bench;
use localixd_contracts::ext::files::Root;
use localixd_core::{GitAnswer, GitCall, GitDone, GitOp};
use tempfile::TempDir;

/// How many files are committed, how many of them change, and how many new ones are added.
const COMMITTED: usize = 1000;
const CHANGED: usize = 600;
const ADDED: usize = 400;

/// git for the fixture's own setup, the machine's config left out.
fn sh(root: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed").into())
    }
}

/// A file's path in a large repository's layout.
fn file(n: usize) -> String {
    format!("packages/module-{:02}/src/feature-{n:04}.rs", n % 50)
}

/// The repository, the daemon's home and the shell, kept until the bench ends.
fn fixture() -> Result<(TempDir, TempDir, Root, GitShell), Box<dyn Error>> {
    let (repo, home) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let root = repo.path().canonicalize()?;
    sh(&root, &["init", "-q", "-b", "main"])?;
    sh(&root, &["config", "user.name", "Bench"])?;
    sh(&root, &["config", "user.email", "bench@example.com"])?;
    sh(&root, &["config", "commit.gpgsign", "false"])?;
    for n in 0..COMMITTED {
        let path = root.join(file(n));
        std::fs::create_dir_all(path.parent().ok_or("a file with no folder")?)?;
        std::fs::write(path, format!("export const n = {n}\n"))?;
    }
    sh(&root, &["add", "."])?;
    sh(&root, &["commit", "-q", "-m", "files"])?;
    for n in 0..CHANGED {
        std::fs::write(root.join(file(n)), format!("export const n = {n} + 1\n"))?;
    }
    for n in COMMITTED..COMMITTED + ADDED {
        std::fs::write(root.join(file(n)), "export {}\n")?;
    }
    let env = BTreeMap::from([
        ("PATH".to_owned(), std::env::var("PATH")?),
        (
            "HOME".to_owned(),
            home.path().to_string_lossy().into_owned(),
        ),
    ]);
    let shell = GitShell::new(&home.path().join(".localixd"), &env);
    let root = Root::try_from(root.to_string_lossy().into_owned())?;
    Ok((repo, home, root, shell))
}

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let (_repo, _home, root, shell) = fixture()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let status = || {
        runtime.block_on(shell.call(GitCall {
            root: root.clone(),
            op: GitOp::Status,
        }))
    };
    // The fixture is what the budget is argued from: every change answered, none cut.
    match status() {
        GitAnswer::Ended(Ok(GitDone::Status(status)))
            if status.files.len() == CHANGED + ADDED && !status.truncated => {}
        other @ GitAnswer::Ended(_) => {
            return Err(format!("the fixture's status: {other:?}").into());
        }
    }
    let mut bench = Bench::from_args();
    bench.measure(
        "status, 1000 changed files",
        Duration::from_millis(60),
        || {
            black_box(status());
        },
    );
    Ok(bench.finish())
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        // A line that does not reach stderr changes nothing: the run fails either way.
        let _said = writeln!(std::io::stderr(), "git bench: {error}");
        ExitCode::FAILURE
    })
}

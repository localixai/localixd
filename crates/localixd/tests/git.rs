//! The shell's git driver (`localixd::git`) over a real temporary repository and the person's own
//! git, as the daemon runs it: each plan through `localixd-process`, the daemon's own folder
//! hidden. What each operation means is `localixd-git`'s and held by its own tests; these hold
//! the driver to carrying every operation to its end and mapping how it ended.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use localixd::git::GitShell;
use localixd_contracts::ext::files::{EntryPath, Root};
use localixd_contracts::ext::git::{
    BranchName, CommitMessage, GitErrorKind, GitState, LogLimit, LogSkip,
};
use localixd_core::{GitAnswer, GitCall, GitDone, GitFailure, GitOp};
use tempfile::TempDir;

/// A new repository on `main` with an identity of its own, the daemon's home inside it (as when
/// a person keeps a repository of their home folder), and the shell's git for it.
struct Repo {
    _folders: (TempDir, TempDir),
    path: PathBuf,
    shell: GitShell,
}

impl Repo {
    fn new() -> Self {
        let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = dir.path().canonicalize().unwrap();
        let env = BTreeMap::from([
            ("PATH".to_owned(), std::env::var("PATH").unwrap()),
            (
                "HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            (
                "XDG_CONFIG_HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            // The daemon's own; no plan passes it on.
            ("GIT_DIR".to_owned(), "/nowhere".to_owned()),
        ]);
        let shell = GitShell::new(&path.join(".localixd"), &env);
        let repo = Self {
            _folders: (dir, home),
            path,
            shell,
        };
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test Person"],
            &["config", "user.email", "test@example.com"],
            &["config", "commit.gpgsign", "false"],
            &["config", "core.hooksPath", "/dev/null"],
        ] {
            sh(&repo.path, args);
        }
        repo
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn call(&self, op: GitOp) -> Result<GitDone, GitFailure> {
        let root = Root::try_from(self.path.to_string_lossy().into_owned()).unwrap();
        let GitAnswer::Ended(ended) = self.shell.call(GitCall { root, op }).await;
        ended
    }

    async fn files(&self) -> Vec<(String, GitState, GitState)> {
        match self.call(GitOp::Status).await {
            Ok(GitDone::Status(status)) => status
                .files
                .into_iter()
                .map(|file| (file.path, file.index, file.worktree))
                .collect(),
            other => panic!("not a status: {other:?}"),
        }
    }
}

/// git for a test's own setup; the machine's config is left out.
fn sh(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn entries(paths: &[&str]) -> Vec<EntryPath> {
    paths
        .iter()
        .map(|path| EntryPath::try_from((*path).to_owned()).unwrap())
        .collect()
}

#[tokio::test]
async fn a_repository_is_read_staged_committed_and_paged_through_the_driver() {
    let repo = Repo::new();
    repo.write("a.txt", "one\n");
    repo.write(".localixd/daemon.db", "the daemon's own\n");
    let untracked = (GitState::Untracked, GitState::Untracked);
    assert_eq!(
        repo.files().await,
        vec![("a.txt".to_owned(), untracked.0, untracked.1)],
        "the daemon's own folder is never listed"
    );

    let staged = repo
        .call(GitOp::Stage(entries(&["a.txt", ".localixd/daemon.db"])))
        .await;
    assert_eq!(staged, Ok(GitDone::Changed));
    assert_eq!(
        repo.files().await,
        vec![("a.txt".to_owned(), GitState::Added, GitState::Unmodified)]
    );

    let message = CommitMessage::try_from("first".to_owned()).unwrap();
    let Ok(GitDone::Committed(hash)) = repo.call(GitOp::Commit(message)).await else {
        panic!("not committed");
    };
    assert_eq!(hash.len(), 40);
    assert_eq!(repo.files().await, Vec::new());

    let page = GitOp::Log {
        skip: LogSkip::new(0).unwrap(),
        limit: LogLimit::new(10).unwrap(),
    };
    let Ok(GitDone::Log(log)) = repo.call(page).await else {
        panic!("not a log");
    };
    assert_eq!(log.commits.len(), 1);
    assert_eq!(
        (
            log.commits[0].hash.as_str(),
            log.commits[0].subject.as_str()
        ),
        (hash.as_str(), "first")
    );
    assert!(!log.more);

    let Ok(GitDone::Branches(branches)) = repo.call(GitOp::Branches).await else {
        panic!("not the branches");
    };
    assert_eq!(branches.current.as_deref(), Some("main"));
    assert_eq!(branches.branches.len(), 1);
}

#[tokio::test]
async fn refusals_and_hidden_paths_are_the_cores_failures() {
    let repo = Repo::new();
    repo.write("a.txt", "one\n");
    sh(&repo.path, &["add", "."]);
    sh(&repo.path, &["commit", "-q", "-m", "first"]);

    let unknown = BranchName::try_from("nowhere".to_owned()).unwrap();
    match repo.call(GitOp::Checkout(unknown)).await {
        Err(GitFailure::Refused(refusal)) => assert_eq!(refusal.kind, GitErrorKind::UnknownBranch),
        other => panic!("not refused: {other:?}"),
    }

    let hidden = GitOp::Diff {
        path: entries(&[".localixd/daemon.db"]).remove(0),
        staged: false,
    };
    assert_eq!(
        repo.call(hidden).await,
        Err(GitFailure::Hidden {
            path: ".localixd/daemon.db".to_owned()
        })
    );

    let nothing = CommitMessage::try_from("empty".to_owned()).unwrap();
    match repo.call(GitOp::Commit(nothing)).await {
        Err(GitFailure::Refused(refusal)) => assert_eq!(refusal.kind, GitErrorKind::NothingStaged),
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn a_folder_in_no_repository_is_refused_as_one() {
    let repo = Repo::new();
    std::fs::remove_dir_all(repo.path.join(".git")).unwrap();
    let message = CommitMessage::try_from("first".to_owned()).unwrap();
    match repo.call(GitOp::Commit(message)).await {
        Err(GitFailure::Refused(refusal)) => {
            assert_eq!(refusal.kind, GitErrorKind::NotARepository);
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn a_shell_given_no_git_fails_the_call_rather_than_hide_nothing() {
    let (mailbox, mut mail) = tokio::sync::mpsc::channel(1);
    let root = Root::try_from("/".to_owned()).unwrap();
    let ask = localixd_contracts::frame::AskId::new(1);
    let call = GitCall {
        root,
        op: GitOp::Status,
    };
    localixd::git::git(mailbox, ask, None, call).await;
    match mail.recv().await {
        Some(localixd::shell::Mail::Input(localixd_core::Input::Git(
            _,
            GitAnswer::Ended(Err(GitFailure::Failed(words))),
        ))) => assert!(words.contains("not set up"), "{words}"),
        other => panic!("not a failure: {other:?}"),
    }
}

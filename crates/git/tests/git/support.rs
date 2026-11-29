//! A repository in a folder of its own and the person's own `git` run for the operations, each
//! plan run exactly as its argv and environment say (the shell's loop over
//! `localixd-process`, written here with `std` so this pure crate needs no adapter).

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

use localixd_contracts::ext::files::{EntryPath, Root};
use localixd_contracts::ext::git::{
    BranchName, CommitMessage, GitErrorKind, GitState, LogLimit, LogSkip,
};
use localixd_git::{Answer, Exit, GitError, GitPath, Hide, Log, Op, Plan, Status, Step, drive};
use tempfile::TempDir;

/// git run for a test's own setup, its output returned; a failing command panics. Every command
/// reads the repository's own config alone, so a test passes the same on a laptop that signs
/// commits and on a runner that has no git config at all.
pub(crate) fn sh(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A folder (a new repository on `main`, or a plain one) and the environment the daemon would
/// give git: `PATH`, and a home of its own, so the machine's own git config never counts.
pub(crate) struct Repo {
    /// The folder and the home, kept until the test ends.
    _folders: (TempDir, TempDir),
    /// The folder's real path.
    pub(crate) path: std::path::PathBuf,
    base: Vec<(OsString, OsString)>,
    /// Every plan run, in order.
    pub(crate) ran: RefCell<Vec<Plan>>,
}

impl Repo {
    /// A plain folder, in no repository.
    pub(crate) fn folder() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        let base = vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("HOME".into(), home.path().into()),
            ("XDG_CONFIG_HOME".into(), home.path().into()),
            // Set in the daemon's own environment; the plan never passes one on.
            ("GIT_DIR".into(), "/nowhere".into()),
        ];
        Self {
            _folders: (dir, home),
            path,
            base,
            ran: RefCell::new(Vec::new()),
        }
    }

    /// A new repository with an identity of its own unless `identity` is false, which makes a
    /// commit through the product fail as it does for a person who never set one.
    pub(crate) fn new(identity: bool) -> Self {
        let repo = Self::folder();
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo.git(&["config", "core.hooksPath", "/dev/null"]);
        if identity {
            repo.git(&["config", "user.name", "Test Person"]);
            repo.git(&["config", "user.email", "test@example.com"]);
        }
        repo
    }

    /// The repository with `a.txt` and `old name.txt` committed.
    pub(crate) fn committed() -> Self {
        let repo = Self::new(true);
        repo.write("a.txt", "one\n");
        repo.write("old name.txt", "moved\n");
        repo.git(&["add", "."]);
        repo.git(&["commit", "-q", "-m", "first"]);
        repo
    }

    pub(crate) fn git(&self, args: &[&str]) -> String {
        sh(&self.path, args)
    }

    pub(crate) fn write(&self, name: &str, text: &str) {
        let path = self.path.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub(crate) fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.path.join(name)).ok()
    }

    pub(crate) fn root(&self) -> Root {
        root(&self.path)
    }

    /// One plan run as the shell runs it: argv, the plan's environment alone, no input, the
    /// output cut at its limit.
    pub(crate) fn run(&self, plan: &Plan) -> Answer {
        self.ran.borrow_mut().push(plan.clone());
        let output = Command::new(plan.program())
            .args(plan.args())
            .env_clear()
            .envs(plan.environment(&self.base))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let cut = output.stdout.len() > plan.limit();
        let mut out = output.stdout;
        out.truncate(plan.limit());
        Answer {
            exit: output.status.code().map_or(Exit::Stopped, Exit::Code),
            out,
            err: output.stderr,
            cut,
        }
    }

    /// An operation driven to its end against this folder's git.
    pub(crate) fn op<O: Op>(&self, step: Step<O>) -> Result<O::Output, GitError> {
        drive(step, |plan| self.run(plan))
    }
}

pub(crate) fn root(path: &Path) -> Root {
    Root::try_from(path.to_str().unwrap().to_owned()).unwrap()
}

pub(crate) fn entry(path: &str) -> EntryPath {
    EntryPath::try_from(path.to_owned()).unwrap()
}

pub(crate) fn paths(paths: &[&str]) -> Vec<GitPath> {
    paths
        .iter()
        .map(|path| GitPath::from(&entry(path)))
        .collect()
}

pub(crate) fn kind<T: std::fmt::Debug>(result: Result<T, GitError>) -> GitErrorKind {
    match result {
        Err(GitError::Refused(refusal)) => refusal.kind,
        other => panic!("not a refusal: {other:?}"),
    }
}

pub(crate) fn states(repo: &Repo) -> Vec<(String, GitState, GitState)> {
    let status = repo
        .op(Status::start(&repo.root(), &Hide::nothing()))
        .unwrap();
    status
        .files
        .into_iter()
        .map(|file| (file.path, file.index, file.worktree))
        .collect()
}

pub(crate) fn state(
    path: &str,
    index: GitState,
    worktree: GitState,
) -> (String, GitState, GitState) {
    (path.to_owned(), index, worktree)
}

pub(crate) fn message(text: &str) -> CommitMessage {
    CommitMessage::try_from(text.to_owned()).unwrap()
}

pub(crate) fn branch(name: &str) -> BranchName {
    BranchName::try_from(name.to_owned()).unwrap()
}

pub(crate) fn log(repo: &Repo, skip: u64, limit: u64) -> (Vec<String>, bool) {
    let step = Log::start(
        &repo.root(),
        LogSkip::new(skip).unwrap(),
        LogLimit::new(limit).unwrap(),
    );
    let page = repo.op(step).unwrap();
    let subjects = page.commits.into_iter().map(|c| c.subject).collect();
    (subjects, page.more)
}

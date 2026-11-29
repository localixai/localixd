//! The shell's half of `_ai.localix/git/*`: a [`GitCall`] carried out by starting `localixd-git`'s
//! operation for its [`GitOp`], running each [`Plan`] it names with `localixd-process` (literal
//! argv and the plan's environment alone, S3; its limit and its one deadline, E5) and handing back
//! each [`Answer`], until it ends. What it ended with is mailed to the core as [`Input::Git`].

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use localixd_contracts::ext::files::{EntryPath, Root};
use localixd_contracts::frame::AskId;
use localixd_core::{GitAnswer, GitCall, GitDone, GitFailure, GitOp, Input};
use localixd_git::{
    Answer, Branches, Checkout, Commit, Diff, Discard, Exit as GitExit, GitError, GitPath, Hide,
    Log, Op, Plan, Stage, Status, Step, Unstage,
};
use localixd_process::{Ended, Exit, Program, Run};

use crate::adapters::Mailbox;
use crate::shell::Mail;

/// How much of the end of git's error output is kept: a refusal quotes its last six lines and a
/// failed read its first 300 characters (`localixd-git`'s `error.rs`), so whole for every message
/// git writes in practice; a hook that writes more is quoted by its end, where its verdict is.
const ERROR_BYTES: usize = 64 * 1024;

/// What every git call of this daemon is run with, built once at the shell's start: the folders
/// no call reaches and the daemon's environment, each plan's base (`Plan::environment`). Cheap to
/// clone: each call's task keeps one.
#[derive(Debug, Clone)]
pub struct GitShell {
    hide: Hide,
    base: Arc<[(OsString, OsString)]>,
}

impl GitShell {
    /// Git for a daemon whose own folder is `home` and whose environment is `env`.
    ///
    /// The whole of `home` is hidden, by its real path: the folder itself covers every entry, made
    /// now or later, with no read of its entries at each call. (Its entries and the folder hide the
    /// same files: the core's gate already refuses a root in the daemon's own folder, so a
    /// repository that holds the folder is the only one it touches.)
    #[must_use]
    pub fn new(home: &Path, env: &BTreeMap<String, String>) -> Self {
        let home = real_path(home).to_string_lossy().into_owned();
        Self {
            hide: Hide::new([home]),
            base: env
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                .collect(),
        }
    }

    /// The daemon's environment every git run starts from (`localixd_git::environment`).
    #[must_use]
    pub fn base(&self) -> Arc<[(OsString, OsString)]> {
        Arc::clone(&self.base)
    }

    /// Carries out `call` to its end: what it ended with, or why not.
    pub async fn call(&self, call: GitCall) -> GitAnswer {
        GitAnswer::Ended(self.ended(&call.root, call.op).await)
    }

    async fn ended(&self, root: &Root, op: GitOp) -> Result<GitDone, GitFailure> {
        let hide = &self.hide;
        match op {
            GitOp::Status => self
                .drive(Status::start(root, hide))
                .await
                .map(|status| GitDone::Status(Box::new(status))),
            GitOp::Diff { path, staged } => self
                .drive(Diff::start(root, &path, staged, hide))
                .await
                .map(GitDone::Diff),
            GitOp::Branches => self
                .drive(Branches::start(root))
                .await
                .map(GitDone::Branches),
            GitOp::Log { skip, limit } => self
                .drive(Log::start(root, skip, limit))
                .await
                .map(GitDone::Log),
            GitOp::Stage(paths) => {
                let paths = git_paths(&paths);
                self.drive(Stage::start(root, &paths, hide)).await?;
                Ok(GitDone::Changed)
            }
            GitOp::Unstage(paths) => {
                let paths = git_paths(&paths);
                self.drive(Unstage::start(root, &paths, hide)).await?;
                Ok(GitDone::Changed)
            }
            GitOp::Commit(message) => self
                .drive(Commit::start(root, &message))
                .await
                .map(GitDone::Committed),
            GitOp::Checkout(branch) => {
                self.drive(Checkout::start(root, &branch)).await?;
                Ok(GitDone::Changed)
            }
            GitOp::Discard(paths) => {
                let paths = git_paths(&paths);
                self.drive(Discard::start(root, &paths, hide)).await?;
                Ok(GitDone::Changed)
            }
        }
    }

    /// `localixd_git::drive` written around awaits: each run named, run, its answer handed back.
    async fn drive<O: Op>(&self, mut step: Step<O>) -> Result<O::Output, GitFailure> {
        loop {
            match step {
                Step::Run(plan, op) => step = op.ran(self.run(&plan).await?),
                Step::Done(result) => return result.map_err(failure),
            }
        }
    }

    /// One plan run as it says; a git that cannot be started fails the call.
    async fn run(&self, plan: &Plan) -> Result<Answer, GitFailure> {
        let program = Program::new(plan.program())
            .args(plan.args())
            .env(plan.environment(&self.base));
        let run = Run::new(program)
            .limit(plan.limit())
            .errors(ERROR_BYTES)
            .deadline(plan.deadline());
        let output = localixd_process::run(&run)
            .await
            .map_err(|error| GitFailure::Failed(error.to_string()))?;
        let exit = match output.ended {
            Ended::Exit(Exit::Code(code)) => GitExit::Code(code),
            Ended::Exit(Exit::Signal(_)) | Ended::TimedOut => GitExit::Stopped,
        };
        Ok(Answer {
            exit,
            out: output.stdout,
            err: output.stderr,
            cut: output.cut,
        })
    }
}

/// Runs `call` and mails the core what it ended with; `None` when the shell was not given its
/// git (`Adapters::serve_git`), which fails the call rather than run git hiding nothing.
pub async fn git(mailbox: Mailbox, ask: AskId, shell: Option<GitShell>, call: GitCall) {
    let answer = match shell {
        Some(shell) => shell.call(call).await,
        None => GitAnswer::Ended(Err(GitFailure::Failed(
            "the daemon's git is not set up".to_owned(),
        ))),
    };
    drop(mailbox.send(Mail::Input(Input::Git(ask, answer))).await);
}

/// The paths a change names, as git is given them.
fn git_paths(paths: &[EntryPath]) -> Vec<GitPath> {
    paths.iter().map(GitPath::from).collect()
}

/// The core's failure for an operation's error.
fn failure(error: GitError) -> GitFailure {
    match error {
        GitError::Refused(refusal) => GitFailure::Refused(refusal),
        GitError::Hidden { path } => GitFailure::Hidden { path },
        failed @ GitError::Failed { .. } => GitFailure::Failed(failed.to_string()),
    }
}

/// A path's real form: its own when it exists, else its nearest existing parent's with the rest, so
/// a home not made yet is hidden where it will be.
fn real_path(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if parent != path => real_path(parent).join(name),
        _ => path.to_path_buf(),
    }
}

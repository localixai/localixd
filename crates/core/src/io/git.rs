//! Git runs the core asks for and their answers: the root is a real path the core read first (S2);
//! the shell drives `localixd-git`'s operation for the call (`Status::start`, `Stage::start`, …)
//! over `localixd-process` runs, hiding the daemon's own folder (`Hide`), and answers what it ended
//! with.

use localixd_contracts::ext::files::{EntryPath, Root};
use localixd_contracts::ext::git::{
    BranchName, CommitMessage, GitBranchesResult, GitDiffResult, GitLogResult, GitRefusal,
    GitStatusResult, LogLimit, LogSkip,
};

/// A git call: what to ask of the repository a folder is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCall {
    /// The folder, by its real path.
    pub root: Root,
    /// What to ask.
    pub op: GitOp,
}

/// What a git call asks; the reads need `files.read`, the changes `git.write` (the gate's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitOp {
    /// The branch, the commit, the upstream and every changed file (`_ai.localix/git/status`).
    Status,
    /// One file's diff (`_ai.localix/git/diff`).
    Diff {
        /// The file.
        path: EntryPath,
        /// The index against the head, else the work tree against the index.
        staged: bool,
    },
    /// The local branches (`_ai.localix/git/branches`).
    Branches,
    /// A page of the head's history (`_ai.localix/git/log`).
    Log {
        /// How many to pass over.
        skip: LogSkip,
        /// How many to answer.
        limit: LogLimit,
    },
    /// Into the index as the work tree has them (`_ai.localix/git/stage`).
    Stage(Vec<EntryPath>),
    /// Back out of the index (`_ai.localix/git/unstage`).
    Unstage(Vec<EntryPath>),
    /// What is staged, committed as the person (`_ai.localix/git/commit`).
    Commit(CommitMessage),
    /// Switched to an existing local branch (`_ai.localix/git/checkout`).
    Checkout(BranchName),
    /// The work tree's changes thrown away (`_ai.localix/git/discard`).
    Discard(Vec<EntryPath>),
}

/// A git run's answer: what the operation ended with, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitAnswer {
    /// The operation ended.
    Ended(Result<GitDone, GitFailure>),
}

/// What a git call ended with, one per kind of answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDone {
    /// A status.
    Status(Box<GitStatusResult>),
    /// A diff.
    Diff(GitDiffResult),
    /// The branches.
    Branches(GitBranchesResult),
    /// A page of history.
    Log(GitLogResult),
    /// A stage, unstage, checkout or discard: answered `{}`.
    Changed,
    /// A commit: its hash.
    Committed(String),
}

/// Why a git call did not end with an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitFailure {
    /// Git refused a change, said as `-32011` with the refusal as its data.
    Refused(GitRefusal),
    /// The path is in a folder no git call reaches: `-32602` `{ path, kind: "outside" }`.
    Hidden {
        /// The path, as asked.
        path: String,
    },
    /// A read failed (`git status failed: …`): the daemon's own error, its words for `details`.
    Failed(String),
}

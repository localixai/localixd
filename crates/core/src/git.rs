//! A folder's repository: the `_ai.localix/git/*` methods. A call's root is read first as the
//! machine has it (S2, `ReadCall::Folder`), then the shell drives `localixd-git`'s operation for it
//! over the person's own git (`Effect::Git`) and its answer or refusal is said in ACP's codes
//! (`files::said`). Nothing is read on a timer: a client reads again when
//! `_ai.localix/files/changed` says the repository changed.

use localixd_contracts::ext::files::{InRoot, Root};
use localixd_contracts::ext::git::{
    GitCheckoutParams, GitCommitParams, GitCommitResult, GitDiffParams, GitLogParams,
    GitPathsParams,
};
use serde_json::Value;

use crate::access::touches::{Touched, Touches};
use crate::files::{given, said};
use crate::io::{GitAnswer, GitCall, GitDone, GitOp, ReadAnswer, ReadCall};
use crate::machine::{self, Caller, HarnessCaller, Machine, Reply};
use crate::route::{Family, Parsed, params};
use crate::{ConnId, HarnessConn, World};

/// A client's request of a folder's repository.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// `_ai.localix/git/status`.
    Status(Box<InRoot>),
    /// `_ai.localix/git/diff`.
    Diff(Box<GitDiffParams>),
    /// `_ai.localix/git/branches`.
    Branches(Box<InRoot>),
    /// `_ai.localix/git/log`.
    Log(Box<GitLogParams>),
    /// `_ai.localix/git/stage`.
    Stage(Box<GitPathsParams>),
    /// `_ai.localix/git/unstage`.
    Unstage(Box<GitPathsParams>),
    /// `_ai.localix/git/commit`.
    Commit(Box<GitCommitParams>),
    /// `_ai.localix/git/checkout`.
    Checkout(Box<GitCheckoutParams>),
    /// `_ai.localix/git/discard`.
    Discard(Box<GitPathsParams>),
}

impl Family for Call {
    fn parse(method: &str, given: Value) -> Parsed<Self> {
        let given = self::given(given);
        Parsed::Mine(match method {
            "_ai.localix/git/status" => params(given).map(|p| Self::Status(Box::new(p))),
            "_ai.localix/git/diff" => params(given).map(|p| Self::Diff(Box::new(p))),
            "_ai.localix/git/branches" => params(given).map(|p| Self::Branches(Box::new(p))),
            "_ai.localix/git/log" => params(given).map(|p| Self::Log(Box::new(p))),
            "_ai.localix/git/stage" => params(given).map(|p| Self::Stage(Box::new(p))),
            "_ai.localix/git/unstage" => params(given).map(|p| Self::Unstage(Box::new(p))),
            "_ai.localix/git/commit" => params(given).map(|p| Self::Commit(Box::new(p))),
            "_ai.localix/git/checkout" => params(given).map(|p| Self::Checkout(Box::new(p))),
            "_ai.localix/git/discard" => params(given).map(|p| Self::Discard(Box::new(p))),
            _ => return Parsed::Other(given),
        })
    }

    fn method(&self) -> &'static str {
        match self {
            Self::Status(_) => "_ai.localix/git/status",
            Self::Diff(_) => "_ai.localix/git/diff",
            Self::Branches(_) => "_ai.localix/git/branches",
            Self::Log(_) => "_ai.localix/git/log",
            Self::Stage(_) => "_ai.localix/git/stage",
            Self::Unstage(_) => "_ai.localix/git/unstage",
            Self::Commit(_) => "_ai.localix/git/commit",
            Self::Checkout(_) => "_ai.localix/git/checkout",
            Self::Discard(_) => "_ai.localix/git/discard",
        }
    }
}

impl Call {
    fn root(&self) -> &Root {
        match self {
            Self::Status(p) | Self::Branches(p) => &p.root,
            Self::Diff(p) => &p.root,
            Self::Log(p) => &p.root,
            Self::Stage(p) | Self::Unstage(p) | Self::Discard(p) => &p.root,
            Self::Commit(p) => &p.root,
            Self::Checkout(p) => &p.root,
        }
    }

    /// What the shell asks git.
    fn op(self) -> GitOp {
        match self {
            Self::Status(_) => GitOp::Status,
            Self::Diff(p) => GitOp::Diff {
                path: p.path,
                staged: p.staged,
            },
            Self::Branches(_) => GitOp::Branches,
            Self::Log(p) => GitOp::Log {
                skip: p.skip,
                limit: p.limit,
            },
            Self::Stage(p) => GitOp::Stage(p.paths),
            Self::Unstage(p) => GitOp::Unstage(p.paths),
            Self::Commit(p) => GitOp::Commit(p.message),
            Self::Checkout(p) => GitOp::Checkout(p.branch),
            Self::Discard(p) => GitOp::Discard(p.paths),
        }
    }
}

/// Every git call touches its root.
impl Touches for Call {
    fn touches(&self) -> Touched<'_> {
        Touched::root(self.root().as_str())
    }
}

/// What the git family waits for.
#[derive(Debug, Clone, PartialEq)]
pub enum Waiting {
    /// The root's real path, before git is asked.
    Root {
        /// Who asked.
        from: Caller,
        /// The root as the call named it.
        root: String,
        /// What git is asked then.
        op: GitOp,
    },
    /// Git's answer.
    Ran(Caller),
}

/// The git family's machine: it keeps nothing between calls.
#[derive(Debug, Default)]
pub struct Git;

impl Git {
    fn rooted(world: &mut World, from: Caller, real: String, op: GitOp) {
        let Ok(root) = Root::try_from(real) else {
            let error = localixd_contracts::acp::Error::internal_error().data("a root too long");
            return world.answer(from.conn, from.req, Err(error));
        };
        let waiting = machine::Waiting::Git(Waiting::Ran(from));
        world.git(GitCall { root, op }, waiting);
    }
}

impl Machine for Git {
    type Call = Call;
    type Note = machine::Unfilled;
    type Waiting = Waiting;
    type Due = machine::Unfilled;
    type HarnessCall = machine::Unfilled;
    type HarnessNote = machine::Unfilled;

    fn call(&mut self, world: &mut World, from: Caller, call: Call) {
        let root = call.root().as_str().to_owned();
        let waiting = machine::Waiting::Git(Waiting::Root {
            from,
            root: root.clone(),
            op: call.op(),
        });
        world.read(ReadCall::Folder(root), waiting);
    }

    fn note(&mut self, _world: &mut World, _conn: ConnId, _note: machine::Unfilled) {}

    fn harness_call(&mut self, _world: &mut World, _from: HarnessCaller, _: machine::Unfilled) {}

    fn harness_note(&mut self, _world: &mut World, _conn: HarnessConn, _: machine::Unfilled) {}

    fn answered(&mut self, world: &mut World, waiting: Waiting, reply: Reply) {
        let other =
            || localixd_contracts::acp::Error::internal_error().data("an answer of another kind");
        match (waiting, reply) {
            (Waiting::Root { from, root, op }, Reply::Read(ReadAnswer::Folder(read))) => {
                match said::work_folder(&root, read) {
                    Ok(folder) => Self::rooted(world, from, folder, op),
                    Err(error) => world.answer(from.conn, from.req, Err(error)),
                }
            }
            (Waiting::Ran(from), Reply::Git(GitAnswer::Ended(ended))) => {
                let answer = match ended {
                    Ok(GitDone::Status(result)) => world.serialized(&result),
                    Ok(GitDone::Diff(result)) => world.serialized(&result),
                    Ok(GitDone::Branches(result)) => world.serialized(&result),
                    Ok(GitDone::Log(result)) => world.serialized(&result),
                    Ok(GitDone::Changed) => Ok(Value::Object(serde_json::Map::new())),
                    Ok(GitDone::Committed(commit)) => {
                        world.serialized(&GitCommitResult { commit, meta: None })
                    }
                    Err(failure) => Err(said::git_failure(&failure)),
                };
                world.answer(from.conn, from.req, answer);
            }
            (Waiting::Root { from, .. } | Waiting::Ran(from), Reply::Rpc(Err(error))) => {
                world.answer(from.conn, from.req, Err(error));
            }
            (Waiting::Root { from, .. } | Waiting::Ran(from), _) => {
                world.answer(from.conn, from.req, Err(other()));
            }
        }
    }

    fn due(&mut self, _world: &mut World, _due: machine::Unfilled) {}

    fn event(&mut self, _world: &mut World, _event: &machine::Event) {}

    fn closed(&mut self, _world: &mut World, _conn: ConnId) {}
}

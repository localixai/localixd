//! The branches and the log, and the head commit other operations ask for.

use localixd_contracts::ext::files::Root;
use localixd_contracts::ext::git::{
    GIT_BRANCHES, GitBranch, GitBranchesResult, GitCommit, GitLogResult, LogLimit, LogSkip,
};
use localixd_contracts::wire::{Count, MAX_SAFE};

use crate::error::{GitError, check, not_a_repository};
use crate::plan::{Answer, Op, Plan, Step};

/// The run that asks for the commit the head points at.
pub(crate) fn head(root: &str) -> Plan {
    Plan::new(root, ["rev-parse", "-q", "--verify", "HEAD^{commit}"])
}

/// What [`head`] answered: the commit, none before the first commit, or a refusal outside a
/// repository.
pub(crate) fn head_commit(answer: &Answer) -> Result<Option<String>, GitError> {
    if answer.exited(0) {
        Ok(Some(answer.text().trim().to_owned()))
    } else if not_a_repository(answer) {
        Err(GitError::not_a_repository())
    } else {
        Ok(None)
    }
}

fn count(n: u64) -> Count {
    Count::new(n.min(MAX_SAFE)).unwrap_or(Count::constant::<0>())
}

/// The number after `word ` in `%(upstream:track,nobracket)` (`ahead 2, behind 1`), else 0.
fn tracked(track: &str, word: &str) -> u64 {
    track
        .match_indices(word)
        .find_map(|(at, _)| {
            let rest = track.get(at + word.len()..)?.strip_prefix(' ')?;
            let digits = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let digits = rest.get(..digits).filter(|d| !d.is_empty())?;
            Some(digits.parse::<u64>().unwrap_or(MAX_SAFE))
        })
        .unwrap_or(0)
}

const BRANCH_FORMAT: &str = "--format=%(refname:lstrip=2)%00%(objectname)%00%(upstream:short)%00%(upstream:track,nobracket)";

/// `for-each-ref` with [`BRANCH_FORMAT`] read: one branch a line, its fields split by NUL.
#[must_use]
pub fn parse_branches(output: &str) -> Vec<GitBranch> {
    output
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut fields = line.split('\0');
            let mut next = || fields.next().unwrap_or_default();
            let (name, head, upstream, track) = (next(), next(), next(), next());
            GitBranch {
                name: name.to_owned(),
                head: head.to_owned(),
                upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
                ahead: count(tracked(track, "ahead")),
                behind: count(tracked(track, "behind")),
                gone: track == "gone",
            }
        })
        .collect()
}

/// `log` with `%H%x00%s%x00%an%x00%aI%x1e` read: one commit a record.
#[must_use]
pub fn parse_log(output: &str) -> Vec<GitCommit> {
    output
        .split('\u{1e}')
        .map(|record| record.strip_prefix('\n').unwrap_or(record))
        .filter(|record| !record.is_empty())
        .map(|record| {
            let mut fields = record.split('\0');
            let mut next = || fields.next().unwrap_or_default().to_owned();
            GitCommit {
                hash: next(),
                subject: next(),
                author: next(),
                date: next(),
            }
        })
        .collect()
}

/// The local branches, the one checked out, and how far each is from its upstream.
#[derive(Debug, Clone)]
pub struct Branches {
    root: String,
    state: Branched,
}

#[derive(Debug, Clone)]
enum Branched {
    Listed,
    Current(Vec<GitBranch>),
}

impl Branches {
    /// The first step: the branches.
    pub fn start(root: &Root) -> Step<Self> {
        let count = format!("--count={}", GIT_BRANCHES + 1);
        let plan = Plan::new(
            root.as_str(),
            ["for-each-ref", BRANCH_FORMAT, count.as_str(), "refs/heads"],
        );
        let branches = Self {
            root: root.as_str().to_owned(),
            state: Branched::Listed,
        };
        Step::Run(plan, branches)
    }
}

impl Op for Branches {
    type Output = GitBranchesResult;

    fn ran(self, answer: Answer) -> Step<Self> {
        match self.state {
            Branched::Listed if !answer.exited(0) && not_a_repository(&answer) => {
                Step::Done(Ok(GitBranchesResult {
                    repository: false,
                    current: None,
                    branches: Vec::new(),
                    truncated: false,
                    meta: None,
                }))
            }
            Branched::Listed => {
                if let Err(error) = check(&answer) {
                    return Step::Done(Err(error));
                }
                let plan = Plan::new(&self.root, ["symbolic-ref", "--short", "-q", "HEAD"]);
                let listed = parse_branches(&answer.text());
                Step::Run(
                    plan,
                    Self {
                        state: Branched::Current(listed),
                        ..self
                    },
                )
            }
            Branched::Current(mut branches) => {
                let said = answer.text();
                let current = Some(said.trim())
                    .filter(|name| answer.exited(0) && !name.is_empty())
                    .map(str::to_owned);
                let truncated = branches.len() > GIT_BRANCHES;
                branches.truncate(GIT_BRANCHES);
                Step::Done(Ok(GitBranchesResult {
                    repository: true,
                    current,
                    branches,
                    truncated,
                    meta: None,
                }))
            }
        }
    }
}

/// A page of the head's history, newest first; none before the first commit.
#[derive(Debug, Clone)]
pub struct Log {
    root: String,
    skip: u64,
    limit: u64,
    state: Logged,
}

#[derive(Debug, Clone, Copy)]
enum Logged {
    Head,
    Page,
}

impl Log {
    /// The first step: whether there is a head.
    pub fn start(root: &Root, skip: LogSkip, limit: LogLimit) -> Step<Self> {
        let log = Self {
            root: root.as_str().to_owned(),
            skip: skip.get(),
            limit: limit.get(),
            state: Logged::Head,
        };
        Step::Run(head(root.as_str()), log)
    }
}

impl Op for Log {
    type Output = GitLogResult;

    fn ran(self, answer: Answer) -> Step<Self> {
        let page = |commits: Vec<GitCommit>, more: bool| GitLogResult {
            commits,
            more,
            meta: None,
        };
        match self.state {
            Logged::Head => match head_commit(&answer) {
                Err(error) => Step::Done(Err(error)),
                Ok(None) => Step::Done(Ok(page(Vec::new(), false))),
                Ok(Some(_)) => {
                    let skip = format!("--skip={}", self.skip);
                    let max = format!("--max-count={}", self.limit.saturating_add(1));
                    let plan = Plan::new(
                        &self.root,
                        [
                            "log",
                            "--no-color",
                            "--no-show-signature",
                            skip.as_str(),
                            max.as_str(),
                            "--format=%H%x00%s%x00%an%x00%aI%x1e",
                            "HEAD",
                            "--",
                        ],
                    );
                    Step::Run(
                        plan,
                        Self {
                            state: Logged::Page,
                            ..self
                        },
                    )
                }
            },
            Logged::Page => Step::Done(check(&answer).map(|()| {
                let mut commits = parse_log(&answer.text());
                let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
                let more = commits.len() > limit;
                commits.truncate(limit);
                page(commits, more)
            })),
        }
    }
}

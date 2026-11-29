//! Switching branches and throwing changes away.

use localixd_contracts::ext::files::Root;
use localixd_contracts::ext::git::{BranchName, GitErrorKind, GitRefusal};

use crate::change::{Each, GitPath, batches};
use crate::error::{GitError, check, said};
use crate::hide::Hide;
use crate::plan::{Answer, CHECKOUT_DEADLINE, Op, Plan, Step};

/// Switches to an existing local branch, refused when it would lose work tree changes.
#[derive(Debug, Clone)]
pub struct Checkout {
    root: String,
    branch: String,
    state: Switching,
}

#[derive(Debug, Clone, Copy)]
enum Switching {
    /// Whether the branch exists.
    Known,
    /// It does not: whether the folder is a repository, to say which refusal.
    Repository,
    /// The switch.
    Switch,
}

/// The files git names as standing in the way of a switch, one per tab-indented line.
fn in_the_way(said: &str) -> Vec<String> {
    said.split('\n')
        .filter(|line| line.starts_with('\t'))
        .map(|line| line.trim().to_owned())
        .collect()
}

impl Checkout {
    /// The first step.
    pub fn start(root: &Root, branch: &BranchName) -> Step<Self> {
        let reference = format!("refs/heads/{}", branch.as_str());
        let plan = Plan::new(
            root.as_str(),
            ["show-ref", "--verify", "--quiet", reference.as_str()],
        );
        let checkout = Self {
            root: root.as_str().to_owned(),
            branch: branch.as_str().to_owned(),
            state: Switching::Known,
        };
        Step::Run(plan, checkout)
    }
}

impl Op for Checkout {
    type Output = ();

    fn ran(self, answer: Answer) -> Step<Self> {
        let root = self.root.clone();
        match self.state {
            Switching::Known if answer.exited(0) => {
                let branch = self.branch.clone();
                let plan = Plan::new(&root, ["switch", "-q", "--no-guess", branch.as_str()])
                    .until(CHECKOUT_DEADLINE);
                Step::Run(
                    plan,
                    Self {
                        state: Switching::Switch,
                        ..self
                    },
                )
            }
            Switching::Known => {
                let plan = Plan::new(&root, ["rev-parse", "--git-dir"]);
                Step::Run(
                    plan,
                    Self {
                        state: Switching::Repository,
                        ..self
                    },
                )
            }
            Switching::Repository => Step::Done(check(&answer).and_then(|()| {
                Err(GitError::refused(
                    GitErrorKind::UnknownBranch,
                    format!("there is no local branch {}", self.branch),
                ))
            })),
            Switching::Switch if answer.exited(0) => Step::Done(Ok(())),
            Switching::Switch => {
                let words = answer.said();
                Step::Done(Err(if words.contains("would be overwritten") {
                    GitError::Refused(GitRefusal {
                        kind: GitErrorKind::WouldOverwrite,
                        message: "changes in the work tree would be lost: commit, stash or discard them first".to_owned(),
                        paths: Some(in_the_way(&words)),
                    })
                } else {
                    GitError::refused(GitErrorKind::Failed, said(&answer))
                }))
            }
        }
    }
}

/// Throws away the work tree's changes of the paths, the index left as it is: tracked files go
/// back to what the index holds, untracked ones (not ignored) are deleted.
#[derive(Debug, Clone)]
pub struct Discard {
    base: Base,
    state: Discarding,
}

/// What stays the same through a discard: the folder, what is hidden, the paths in batches.
#[derive(Debug, Clone)]
struct Base {
    root: String,
    hide: Hide,
    batches: Vec<Vec<String>>,
}

#[derive(Debug, Clone)]
enum Discarding {
    /// Which of the paths git tracks, batch by batch.
    Tracked { at: usize, found: Vec<String> },
    /// Which are untracked and not ignored, the tracked ones known.
    Untracked {
        at: usize,
        tracked: Vec<String>,
        found: Vec<String>,
    },
    /// The tracked ones back to the index, the untracked ones next.
    Restore { each: Each, untracked: Vec<String> },
    /// The untracked ones deleted.
    Clean(Each),
}

impl Discard {
    /// The first step: which of the paths git tracks.
    pub fn start(root: &Root, paths: &[GitPath], hide: &Hide) -> Step<Self> {
        let batches = batches(paths.iter().map(GitPath::as_str))
            .into_iter()
            .map(|batch| batch.into_iter().map(str::to_owned).collect())
            .collect();
        let base = Base {
            root: root.as_str().to_owned(),
            hide: hide.clone(),
            batches,
        };
        base.tracked(0, Vec::new())
    }
}

impl Base {
    fn with(self, state: Discarding) -> Discard {
        Discard { base: self, state }
    }

    /// `ls-files -z [others] -- <batch at>`, or none when every batch is listed.
    fn listing(&self, at: usize, others: bool) -> Option<Plan> {
        let batch = self.batches.get(at)?;
        let mut args: Vec<String> = vec!["ls-files".to_owned(), "-z".to_owned()];
        if others {
            args.extend(["--others", "--exclude-standard"].map(str::to_owned));
        }
        args.push("--".to_owned());
        args.extend(batch.iter().cloned());
        Some(Plan::owned(&self.root, args))
    }

    fn tracked(self, at: usize, found: Vec<String>) -> Step<Discard> {
        match self.listing(at, false) {
            Some(plan) => Step::Run(plan, self.with(Discarding::Tracked { at, found })),
            None => self.untracked(0, found, Vec::new()),
        }
    }

    fn untracked(self, at: usize, tracked: Vec<String>, found: Vec<String>) -> Step<Discard> {
        match self.listing(at, true) {
            Some(plan) => Step::Run(
                plan,
                self.with(Discarding::Untracked { at, tracked, found }),
            ),
            None => self.restore(&tracked, found),
        }
    }

    fn restore(self, tracked: &[String], untracked: Vec<String>) -> Step<Discard> {
        if tracked.is_empty() {
            return self.clean(&untracked);
        }
        match Each::start(&self.root, &["restore", "--worktree"], tracked, &self.hide) {
            Step::Run(plan, each) => {
                Step::Run(plan, self.with(Discarding::Restore { each, untracked }))
            }
            Step::Done(Ok(())) => self.clean(&untracked),
            Step::Done(Err(error)) => Step::Done(Err(error)),
        }
    }

    fn clean(self, untracked: &[String]) -> Step<Discard> {
        if untracked.is_empty() {
            return Step::Done(Ok(()));
        }
        Each::start(&self.root, &["clean", "-f", "-q"], untracked, &self.hide)
            .within(|each| self.with(Discarding::Clean(each)))
    }

    /// The names a listing answered, none in a hidden folder.
    fn names(&self, answer: &Answer) -> Result<Vec<String>, GitError> {
        check(answer)?;
        let text = answer.text();
        Ok(text
            .split('\0')
            .filter(|name| !name.is_empty() && !self.hide.covers(&self.root, name))
            .map(str::to_owned)
            .collect())
    }
}

impl Op for Discard {
    type Output = ();

    fn ran(self, answer: Answer) -> Step<Self> {
        let Self { base, state } = self;
        match state {
            Discarding::Tracked { at, mut found } => match base.names(&answer) {
                Err(error) => Step::Done(Err(error)),
                Ok(names) => {
                    found.extend(names);
                    base.tracked(at + 1, found)
                }
            },
            Discarding::Untracked {
                at,
                tracked,
                mut found,
            } => match base.names(&answer) {
                Err(error) => Step::Done(Err(error)),
                Ok(names) => {
                    found.extend(names);
                    base.untracked(at + 1, tracked, found)
                }
            },
            Discarding::Restore { each, untracked } => match each.ran(answer) {
                Step::Run(plan, each) => {
                    Step::Run(plan, base.with(Discarding::Restore { each, untracked }))
                }
                Step::Done(Ok(())) => base.clean(&untracked),
                Step::Done(Err(error)) => Step::Done(Err(error)),
            },
            Discarding::Clean(each) => each
                .ran(answer)
                .within(|each| base.with(Discarding::Clean(each))),
        }
    }
}

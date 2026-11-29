//! Committing what is staged.

use localixd_contracts::ext::files::Root;
use localixd_contracts::ext::git::{CommitMessage, GitErrorKind};

use crate::error::{GitError, check};
use crate::plan::{Answer, COMMIT_DEADLINE, Op, Plan, Step};
use crate::refs::{head, head_commit};

/// Commits what is staged, as the person: their `user.name` and `user.email` (refused without
/// them, rather than a name git would guess), their hooks and signing. Answers the new commit.
#[derive(Debug, Clone)]
pub struct Commit {
    root: String,
    message: String,
    state: Committing,
}

#[derive(Debug, Clone, Copy)]
enum Committing {
    /// The head, for the refusal of a folder in no repository.
    Repository,
    /// Whether anything is staged.
    Staged,
    /// The person's name, then their email.
    Name,
    Email,
    /// The commit itself.
    Commit,
    /// The new head.
    Made,
}

impl Commit {
    /// The first step.
    pub fn start(root: &Root, message: &CommitMessage) -> Step<Self> {
        let commit = Self {
            root: root.as_str().to_owned(),
            message: message.as_str().to_owned(),
            state: Committing::Repository,
        };
        Step::Run(head(root.as_str()), commit)
    }

    fn then(self, state: Committing, plan: Plan) -> Step<Self> {
        Step::Run(plan, Self { state, ..self })
    }
}

/// Whether `git config --get` found a value that is not blank.
fn configured(answer: &Answer) -> bool {
    answer.exited(0) && !answer.text().trim().is_empty()
}

fn no_identity() -> GitError {
    GitError::refused(
        GitErrorKind::NoIdentity,
        "git has no user.name or user.email to commit as",
    )
}

impl Op for Commit {
    type Output = String;

    fn ran(self, answer: Answer) -> Step<Self> {
        let root = self.root.clone();
        match self.state {
            Committing::Repository => match head_commit(&answer) {
                Err(error) => Step::Done(Err(error)),
                Ok(_) => self.then(
                    Committing::Staged,
                    Plan::new(&root, ["diff", "--cached", "--quiet"]),
                ),
            },
            Committing::Staged if answer.exited(0) => Step::Done(Err(GitError::refused(
                GitErrorKind::NothingStaged,
                "nothing is staged to commit",
            ))),
            Committing::Staged => match (answer.exited(1), check(&answer)) {
                (false, Err(error)) => Step::Done(Err(error)),
                _ => self.then(
                    Committing::Name,
                    Plan::new(&root, ["config", "--get", "user.name"]),
                ),
            },
            Committing::Name | Committing::Email if !configured(&answer) => {
                Step::Done(Err(no_identity()))
            }
            Committing::Name => self.then(
                Committing::Email,
                Plan::new(&root, ["config", "--get", "user.email"]),
            ),
            Committing::Email => {
                let message = self.message.clone();
                let plan = Plan::new(&root, ["commit", "-q", "-m", message.as_str()])
                    .until(COMMIT_DEADLINE);
                self.then(Committing::Commit, plan)
            }
            Committing::Commit => match check(&answer) {
                Err(error) => Step::Done(Err(error)),
                Ok(()) => self.then(Committing::Made, head(&root)),
            },
            Committing::Made => Step::Done(head_commit(&answer).and_then(|made| {
                made.ok_or_else(|| {
                    GitError::refused(GitErrorKind::Failed, "the commit was not made")
                })
            })),
        }
    }
}

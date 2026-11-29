//! A repository's status: the operation that asks for it, and its answer as
//! the wire's.

use localixd_contracts::ext::files::Root;
use localixd_contracts::ext::git::{GIT_FILES, GitStatusResult};
use localixd_contracts::wire::{Count, MAX_SAFE};

use crate::error::{GitError, not_a_repository};
use crate::hide::{Hide, InRepository, excluding, locate, located};
use crate::plan::{Answer, Op, Pathspecs, Plan, Step};
use crate::porcelain::{Parsed, parse_status};

/// The status of the repository of a folder: `repository: false` when it is in none.
#[derive(Debug, Clone)]
pub struct Status {
    root: String,
    hide: Hide,
    state: Asked,
}

#[derive(Debug, Clone)]
enum Asked {
    /// Where the repository's top is, as hidden folders are in play.
    Top,
    /// The status, with what of the hidden folders is in this repository.
    Status(Option<InRepository>),
}

impl Status {
    /// The first step: where the repository is when something is hidden, else the status.
    pub fn start(root: &Root, hide: &Hide) -> Step<Self> {
        let status = Self {
            root: root.as_str().to_owned(),
            hide: hide.clone(),
            state: Asked::Top,
        };
        if hide.is_empty() {
            status.read(None)
        } else {
            Step::Run(locate(root.as_str()), status)
        }
    }

    /// The whole repository, as ever; a hidden folder in it is left out of the run.
    fn read(self, hidden: Option<InRepository>) -> Step<Self> {
        let mut args: Vec<String> = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ]
        .map(str::to_owned)
        .to_vec();
        let mut pathspecs = Pathspecs::Literal;
        if let Some(hidden) = &hidden {
            args.extend(["--".to_owned(), ":(top,literal)".to_owned()]);
            args.extend(excluding(hidden));
            pathspecs = Pathspecs::Magic;
        }
        let plan = Plan::owned(&self.root, args).reading(pathspecs);
        Step::Run(
            plan,
            Self {
                state: Asked::Status(hidden),
                ..self
            },
        )
    }

    fn answer(
        &self,
        answer: &Answer,
        hidden: Option<&InRepository>,
    ) -> Result<GitStatusResult, GitError> {
        if !answer.exited(0) {
            if not_a_repository(answer) {
                return Ok(outside());
            }
            return Err(GitError::failed("status", answer));
        }
        // Dropped from what it says (paths from the top, as `-z` gives them), should a path name
        // a hidden folder all the same: a rename out of one.
        let parsed = parse_status(&answer.out, GIT_FILES, |file| {
            hidden.is_none_or(|hidden| {
                !self.hide.covers(&hidden.top, &file.path)
                    && file
                        .from
                        .as_deref()
                        .is_none_or(|from| !self.hide.covers(&hidden.top, from))
            })
        });
        Ok(result(parsed, answer.cut))
    }
}

impl Op for Status {
    type Output = GitStatusResult;

    fn ran(self, answer: Answer) -> Step<Self> {
        match self.state {
            Asked::Top => {
                let hidden = located(&self.hide, &answer);
                self.read(hidden)
            }
            Asked::Status(ref hidden) => Step::Done(self.answer(&answer, hidden.as_ref())),
        }
    }
}

/// The answer for a folder in no repository.
fn outside() -> GitStatusResult {
    GitStatusResult {
        repository: false,
        ..result(Parsed::default(), false)
    }
}

/// What was parsed as the wire's answer; `truncated` when the output was cut or files were left.
#[must_use]
pub fn result(parsed: Parsed, cut: bool) -> GitStatusResult {
    let Parsed {
        branch,
        files,
        more,
    } = parsed;
    GitStatusResult {
        repository: true,
        branch: branch.branch,
        head: branch.head,
        upstream: branch.upstream,
        ahead: safe(branch.ahead),
        behind: safe(branch.behind),
        files,
        truncated: cut || more,
        meta: None,
    }
}

fn safe(n: u64) -> Count {
    Count::new(n.min(MAX_SAFE)).unwrap_or(Count::constant::<0>())
}

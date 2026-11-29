//! What a person changes: staging and unstaging; the paths a change names go
//! in runs whose command lines stay short, never reaching a hidden folder.

use std::collections::VecDeque;

use localixd_contracts::ext::files::{EntryPath, RelativePath, Root};

use crate::error::check;
use crate::hide::{Hide, InRepository, locate, located, pathspecs};
use crate::plan::{Answer, Op, Plan, Step};
use crate::refs::{head, head_commit};

/// The most bytes of paths one command line carries; more go in another run.
pub const BATCH_BYTES: usize = 64 * 1024;

/// A path a change names, relative to the folder: an entry, or the folder itself (`.`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitPath(String);

impl GitPath {
    /// The folder itself.
    #[must_use]
    pub fn root() -> Self {
        Self(".".to_owned())
    }

    /// The path as git is given it (after `--`, so never an option).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&EntryPath> for GitPath {
    fn from(path: &EntryPath) -> Self {
        Self(path.as_str().to_owned())
    }
}

impl From<&RelativePath> for GitPath {
    fn from(path: &RelativePath) -> Self {
        let path = path.as_str();
        if path.is_empty() {
            Self::root()
        } else {
            Self(path.to_owned())
        }
    }
}

/// `paths` in order, in runs of at most [`BATCH_BYTES`] (a path and its separator each), every
/// run holding at least one path.
pub fn batches<'p>(paths: impl IntoIterator<Item = &'p str>) -> Vec<Vec<&'p str>> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut batch: Vec<&str> = Vec::new();
    let mut size = 0_usize;
    for path in paths {
        if !batch.is_empty() && size.saturating_add(path.len()) > BATCH_BYTES {
            out.push(std::mem::take(&mut batch));
            size = 0;
        }
        batch.push(path);
        size = size.saturating_add(path.len()).saturating_add(1);
    }
    if !batch.is_empty() {
        out.push(batch);
    }
    out
}

/// `args -- <paths>` over the paths in batches, each run checked, never reaching a hidden
/// folder: the part staging, unstaging and discarding share.
#[derive(Debug, Clone)]
pub(crate) struct Each {
    root: String,
    args: &'static [&'static str],
    batches: VecDeque<Vec<String>>,
    hide: Hide,
    phase: Phase,
}

/// Where a batched run is: asking where the repository is, or running its batches.
#[derive(Debug, Clone)]
enum Phase {
    Top,
    Paths(Option<InRepository>),
}

impl Each {
    pub(crate) fn start(
        root: &str,
        args: &'static [&'static str],
        paths: &[String],
        hide: &Hide,
    ) -> Step<Self> {
        let batches = batches(paths.iter().map(String::as_str))
            .into_iter()
            .map(|batch| batch.into_iter().map(str::to_owned).collect())
            .collect();
        let each = Self {
            root: root.to_owned(),
            args,
            batches,
            hide: hide.clone(),
            phase: Phase::Top,
        };
        if hide.is_empty() {
            each.next(None)
        } else {
            Step::Run(locate(root), each)
        }
    }

    fn next(mut self, hidden: Option<InRepository>) -> Step<Self> {
        let Some(batch) = self.batches.pop_front() else {
            return Step::Done(Ok(()));
        };
        let (specs, reading) = pathspecs(hidden.as_ref(), batch.iter().map(String::as_str));
        let mut args: Vec<String> = self.args.iter().map(|arg| (*arg).to_owned()).collect();
        args.push("--".to_owned());
        args.extend(specs);
        let plan = Plan::owned(&self.root, args).reading(reading);
        self.phase = Phase::Paths(hidden);
        Step::Run(plan, self)
    }
}

impl Op for Each {
    type Output = ();

    fn ran(mut self, answer: Answer) -> Step<Self> {
        match std::mem::replace(&mut self.phase, Phase::Top) {
            Phase::Top => {
                let hidden = located(&self.hide, &answer);
                self.next(hidden)
            }
            Phase::Paths(hidden) => match check(&answer) {
                Ok(()) => self.next(hidden),
                Err(error) => Step::Done(Err(error)),
            },
        }
    }
}

fn owned(paths: &[GitPath]) -> Vec<String> {
    paths.iter().map(|path| path.0.clone()).collect()
}

/// The work tree's state of the paths into the index, deleted files included.
#[derive(Debug, Clone)]
pub struct Stage(Each);

impl Stage {
    /// The first step.
    pub fn start(root: &Root, paths: &[GitPath], hide: &Hide) -> Step<Self> {
        Each::start(root.as_str(), &["add", "-A"], &owned(paths), hide).within(Self)
    }
}

impl Op for Stage {
    type Output = ();

    fn ran(self, answer: Answer) -> Step<Self> {
        self.0.ran(answer).within(Self)
    }
}

/// The paths out of the index, back to the head; before the first commit, out of it altogether.
#[derive(Debug, Clone)]
pub struct Unstage(Unstaging);

#[derive(Debug, Clone)]
enum Unstaging {
    Head {
        root: String,
        paths: Vec<String>,
        hide: Hide,
    },
    Paths(Each),
}

impl Unstage {
    /// The first step: whether there is a head.
    pub fn start(root: &Root, paths: &[GitPath], hide: &Hide) -> Step<Self> {
        let head = Unstaging::Head {
            root: root.as_str().to_owned(),
            paths: owned(paths),
            hide: hide.clone(),
        };
        Step::Run(self::head(root.as_str()), Self(head))
    }
}

impl Op for Unstage {
    type Output = ();

    fn ran(self, answer: Answer) -> Step<Self> {
        let wrap = |each| Self(Unstaging::Paths(each));
        match self.0 {
            Unstaging::Paths(each) => each.ran(answer).within(wrap),
            Unstaging::Head { root, paths, hide } => {
                let args: &'static [&'static str] = match head_commit(&answer) {
                    Err(error) => return Step::Done(Err(error)),
                    Ok(None) => &["rm", "--cached", "-r", "-q", "--ignore-unmatch"],
                    Ok(Some(_)) => &["restore", "--staged"],
                };
                Each::start(&root, args, &paths, &hide).within(wrap)
            }
        }
    }
}

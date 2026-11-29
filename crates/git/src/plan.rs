//! One run of git as data (a [`Plan`]), what it answered (an [`Answer`]), and the operations
//! that are sequences of runs ([`Op`], [`Step`]). An operation never runs anything: it names its
//! next run and is handed that run's answer, so the same operation is driven by the shell over
//! `localixd-process` and by a test over a scripted git (P1).

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use crate::error::GitError;

/// How long one git command may take.
pub const READ_DEADLINE: Duration = Duration::from_secs(10);
/// How long a commit may take: the person's own hooks run in it.
pub const COMMIT_DEADLINE: Duration = Duration::from_secs(120);
/// How long switching branches may take: a large work tree is rewritten.
pub const CHECKOUT_DEADLINE: Duration = Duration::from_secs(60);
/// How much of a command's output is read; past it the run is cut and stopped.
pub const OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// What every run says after the folder and before its own arguments: paths printed as they are
/// (not quoted octal), and no optional locks, so reading never writes the index and never wakes
/// the folder's watch.
const PREFIX: [&str; 3] = ["-c", "core.quotepath=false", "--no-optional-locks"];

/// The variables of the base environment a run never inherits: any `GIT_*` could point git at
/// another repository, index or work tree, and the locale is set to the one git's words are read
/// in.
fn overridden(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.starts_with(b"GIT_") || name == b"LC_ALL"
}

/// The environment every git run of the daemon has, a plan's or another reader's (the files
/// search's `git ls-files`): `base` (the daemon's, read once at start) without what
/// [`overridden`] names, then never asking on a terminal, no optional locks and the C locale, so
/// git's words are the ones read.
pub fn environment(
    base: &[(OsString, OsString)],
) -> impl Iterator<Item = (&OsStr, &OsStr)> + use<'_> {
    let set = [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("LC_ALL", "C"),
    ];
    base.iter()
        .filter(|(name, _)| !overridden(name))
        .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
        .chain(set.map(|(name, value)| (OsStr::new(name), OsStr::new(value))))
}

/// How git reads the paths a run names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pathspecs {
    /// Every path is a path, never a pathspec: `*` is no glob, `:/` no way out
    /// (`GIT_LITERAL_PATHSPECS=1`).
    Literal,
    /// Each path says how it is read itself (`:(literal)…`, `:(exclude,literal)…`), so hidden
    /// folders can be left out (`hide.rs`).
    Magic,
}

/// One run of the person's own `git`: literal argv (never a shell, S3), the environment it is
/// given, how much of its output is read and by when it must end.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Plan {
    root: String,
    args: Vec<String>,
    pathspecs: Pathspecs,
    limit: usize,
    deadline: Duration,
}

impl Plan {
    /// `git … args` in `root`, paths literal, the default limit and deadline.
    pub(crate) fn new<const N: usize>(root: &str, args: [&str; N]) -> Self {
        Self::owned(root, args.iter().map(|arg| (*arg).to_owned()).collect())
    }

    /// As [`Plan::new`], with arguments already owned.
    pub(crate) fn owned(root: &str, args: Vec<String>) -> Self {
        Self {
            root: root.to_owned(),
            args,
            pathspecs: Pathspecs::Literal,
            limit: OUTPUT_BYTES,
            deadline: READ_DEADLINE,
        }
    }

    /// The same run, its paths read as [`Pathspecs`] says.
    pub(crate) fn reading(mut self, pathspecs: Pathspecs) -> Self {
        self.pathspecs = pathspecs;
        self
    }

    /// The same run, reading at most `limit` bytes of its output.
    pub(crate) fn limited(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// The same run, given until `deadline` to end.
    pub(crate) fn until(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// The program: `git`, found on the `PATH` of [`Plan::environment`].
    #[must_use]
    pub fn program(&self) -> &'static str {
        "git"
    }

    /// Every argument after the program, in order: `-C root`, the prefix, the run's own.
    pub fn args(&self) -> impl Iterator<Item = &str> {
        ["-C", self.root.as_str()]
            .into_iter()
            .chain(PREFIX)
            .chain(self.args.iter().map(String::as_str))
    }

    /// The environment git runs with: [`environment`], and paths as [`Pathspecs`] says.
    pub fn environment<'a>(
        &self,
        base: &'a [(OsString, OsString)],
    ) -> impl Iterator<Item = (&'a OsStr, &'a OsStr)> + use<'a> {
        let literal = match self.pathspecs {
            Pathspecs::Literal => "1",
            Pathspecs::Magic => "0",
        };
        environment(base).chain([(OsStr::new("GIT_LITERAL_PATHSPECS"), OsStr::new(literal))])
    }

    /// How many bytes of the output are read.
    #[must_use]
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// How long the run may take.
    #[must_use]
    pub fn deadline(&self) -> Duration {
        self.deadline
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// It exited with this code.
    Code(i32),
    /// It was ended without a code: by a signal, its deadline, or its output cut.
    Stopped,
}

/// What one run answered, as the driver read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// How it ended.
    pub exit: Exit,
    /// Its output, at most [`Plan::limit`] bytes.
    pub out: Vec<u8>,
    /// Its error output: what git said, read for its words (enough of its end for the last
    /// lines a refusal quotes).
    pub err: Vec<u8>,
    /// The output was longer than [`Plan::limit`] and was cut there.
    pub cut: bool,
}

impl Answer {
    /// Whether it exited with `code`.
    #[must_use]
    pub fn exited(&self, code: i32) -> bool {
        self.exit == Exit::Code(code)
    }

    /// The output as text, invalid UTF-8 replaced (U+FFFD).
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    /// The error output as text, likewise.
    #[must_use]
    pub fn said(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.err)
    }
}

/// An operation of several runs, as a state machine: each state waits for the answer to the one
/// run it named, so an answer can only go where it was asked for (P3).
pub trait Op: Sized {
    /// What the operation ends with.
    type Output;

    /// The answer to the run this state named: the next run, or the end.
    fn ran(self, answer: Answer) -> Step<Self>;
}

/// What an operation does next.
#[must_use]
pub enum Step<O: Op> {
    /// Run this, then hand its answer to the operation (`O::ran`).
    Run(Plan, O),
    /// The operation is over.
    Done(Result<O::Output, GitError>),
}

impl<O: Op> Step<O> {
    /// The same step of an operation that wraps `O` (a part run inside a larger operation).
    pub(crate) fn within<P: Op<Output = O::Output>>(self, wrap: impl FnOnce(O) -> P) -> Step<P> {
        match self {
            Self::Run(plan, op) => Step::Run(plan, wrap(op)),
            Self::Done(result) => Step::Done(result),
        }
    }
}

/// Drives an operation to its end, each run answered by `run`: the shell's loop, written once.
/// A synchronous `run` serves tests; the shell writes the same loop around its awaits.
///
/// # Errors
/// The operation's own [`GitError`].
pub fn drive<O: Op>(
    mut step: Step<O>,
    mut run: impl FnMut(&Plan) -> Answer,
) -> Result<O::Output, GitError> {
    loop {
        match step {
            Step::Run(plan, op) => step = op.ran(run(&plan)),
            Step::Done(result) => return result,
        }
    }
}

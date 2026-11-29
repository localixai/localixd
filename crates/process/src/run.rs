//! One bounded run of a program (git, the version probes): its input
//! written, the head of its output and the tail of its error output read, all by one deadline;
//! past the deadline, or once the output is longer than its limit, its group is stopped.

use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use rustix::process::Signal;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;
use tokio::time::{Instant, timeout_at};

use crate::capture::{Tail, count, head, tail};
use crate::error::ProcessError;
use crate::group::{Group, STOP_GRACE};
use crate::program::{Exit, Program};
use crate::spawn::{Spawned, spawn};

/// A run of a program, bounded in time and in what is read of it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Run {
    program: Program,
    input: Option<Vec<u8>>,
    limit: usize,
    keep: bool,
    errors: usize,
    deadline: Duration,
    grace: Duration,
}

impl Run {
    /// `program` with no input, 1 MiB of its output read, its error output not read, 10 s to
    /// end and the group's grace ([`STOP_GRACE`]) when stopped.
    pub fn new(program: Program) -> Self {
        Self {
            program,
            input: None,
            limit: 1024 * 1024,
            keep: true,
            errors: 0,
            deadline: Duration::from_secs(10),
            grace: STOP_GRACE,
        }
    }

    /// The same run, `bytes` written to its input, which is then closed.
    pub fn input(mut self, bytes: Vec<u8>) -> Self {
        self.input = Some(bytes);
        self
    }

    /// The same run, at most `bytes` of its output read; past them it is cut and stopped.
    pub fn limit(mut self, bytes: usize) -> Self {
        self.limit = bytes;
        self
    }

    /// The same run, its output counted against the limit and not kept: `stdout` stays empty
    /// and `cut` says whether more than the limit came (how much an archive unpacks to, read
    /// through a pipe and never written anywhere).
    pub fn counted(mut self) -> Self {
        self.keep = false;
        self
    }

    /// The same run, the last `bytes` of its error output kept (0: not read at all).
    pub fn errors(mut self, bytes: usize) -> Self {
        self.errors = bytes;
        self
    }

    /// The same run, stopped when it has not ended `deadline` after it started.
    pub fn deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// The same run, its group given `grace` between SIGTERM and SIGKILL when stopped (zero:
    /// SIGKILL at once, and nothing more awaited).
    pub fn grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Its leader ended so (stopped by us when its output was cut, or after it ended while
    /// what it left kept the output open to the deadline).
    Exit(Exit),
    /// Its deadline came first: its group was stopped.
    TimedOut,
}

/// What a run answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// How it ended.
    pub ended: Ended,
    /// The head of its output, at most the limit.
    pub stdout: Vec<u8>,
    /// Its output was longer than the limit.
    pub cut: bool,
    /// The tail of its error output.
    pub stderr: Vec<u8>,
    /// How many of its tries found its program busy before it started (0 nearly always).
    pub busy: u32,
}

/// Starts the run's program, its pipes as the run reads them, at the head of its group; a busy
/// program is tried again (`spawn.rs`).
async fn start(run: &Run) -> Result<(Spawned, Group), ProcessError> {
    let piped = |on: bool| if on { Stdio::piped() } else { Stdio::null() };
    let mut command = run.program.command();
    command
        .stdin(piped(run.input.is_some()))
        .stdout(Stdio::piped())
        .stderr(piped(run.errors > 0));
    let spawned = spawn(&mut command, &run.program.name()).await?;
    let group = Group::of(&spawned.child).ok_or_else(|| ProcessError::NoId {
        program: run.program.name(),
    })?;
    Ok((spawned, group))
}

/// What the pipes came to: the output cut at its limit, or read whole and the leader ended.
enum Exchanged {
    Cut,
    Ended(ExitStatus),
}

/// The input written, the output and the error output read, then the leader awaited. What
/// was read stays in `out` and `err` should this be dropped at the deadline.
async fn exchange(
    run: &Run,
    child: &mut Child,
    out: &mut Vec<u8>,
    err: &mut Tail,
) -> Result<Exchanged, ProcessError> {
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let write = async {
        if let (Some(mut pipe), Some(bytes)) = (stdin, &run.input) {
            // A child that ends without reading its input answers by its exit, not by this
            // write's broken pipe.
            let _unread = pipe.write_all(bytes).await;
        }
    };
    let read_out = async {
        match stdout {
            Some(pipe) if run.keep => head(pipe, run.limit, out).await,
            Some(pipe) => count(pipe, run.limit).await,
            None => Ok(false),
        }
    };
    let read_err = async {
        match stderr {
            Some(pipe) => tail(pipe, err).await,
            None => Ok(()),
        }
    };
    let ((), cut, read) = tokio::join!(write, read_out, read_err);
    let failed = |source| ProcessError::Read {
        program: run.program.name(),
        source,
    };
    if cut.map_err(failed)? {
        return Ok(Exchanged::Cut);
    }
    read.map_err(failed)?;
    let status = child.wait().await.map_err(|source| ProcessError::Wait {
        program: run.program.name(),
        source,
    })?;
    Ok(Exchanged::Ended(status))
}

/// Runs `run` to its end, its deadline or its output's limit, whichever is first. Its group is
/// stopped at the deadline or the limit, and killed should this future be dropped.
///
/// # Errors
/// [`ProcessError`] when it does not start or its pipes fail.
pub async fn run(run: &Run) -> Result<Output, ProcessError> {
    crate::signals::children_get_default_signals();
    let (Spawned { mut child, busy }, mut group) = start(run).await?;
    // One deadline at a known moment (E5).
    let deadline = Instant::now()
        .checked_add(run.deadline)
        .unwrap_or_else(Instant::now);
    let mut out = Vec::with_capacity(run.limit.min(64 * 1024));
    let mut err = Tail::new(run.errors);
    let outcome = timeout_at(deadline, exchange(run, &mut child, &mut out, &mut err)).await;
    let cut = matches!(outcome, Ok(Ok(Exchanged::Cut)));
    let ended = match outcome {
        Ok(Ok(Exchanged::Ended(status))) => {
            // It ended whole: what it left behind on purpose (a hook's background job) stays.
            group.disarm();
            Ended::Exit(Exit::from(status))
        }
        Ok(Ok(Exchanged::Cut)) => {
            let stopped = group.stop(child.wait(), run.grace).await;
            let status = stopped.or_else(|| child.try_wait().ok().flatten());
            Ended::Exit(status.map_or(Exit::Signal(Signal::KILL.as_raw()), Exit::from))
        }
        Ok(Err(error)) => {
            group.stop(child.wait(), run.grace).await;
            return Err(error);
        }
        Err(_late) => {
            // The leader may have ended while what it left kept the output open.
            let status = child.try_wait().ok().flatten();
            group.stop(child.wait(), run.grace).await;
            status.map_or(Ended::TimedOut, |status| Ended::Exit(Exit::from(status)))
        }
    };
    Ok(Output {
        ended,
        stdout: out,
        cut,
        stderr: err.into_bytes(),
        busy,
    })
}

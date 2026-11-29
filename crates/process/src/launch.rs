//! A long-lived child spoken to over its standard input and output (a harness, a usage probe
//! speaking line RPC): at the head of its own process group, its
//! error output's last lines kept to say why it ended, stopped as a group, and killed with its
//! group should whatever owns it go first.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use rustix::process::Signal;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::time::{Instant, timeout_at};

use crate::capture::Lines;
use crate::error::ProcessError;
use crate::group::{Group, STOP_GRACE};
use crate::program::{Exit, Program};
use crate::spawn::{Spawned, spawn};

/// How a long-lived child is started.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Launch {
    program: Program,
    lines: usize,
    grace: Duration,
}

impl Launch {
    /// `program`, the last 40 lines of its error output kept, [`STOP_GRACE`] when stopped.
    pub fn new(program: Program) -> Self {
        Self {
            program,
            lines: 40,
            grace: STOP_GRACE,
        }
    }

    /// The same launch, the last `lines` lines of its error output kept (0: not read at all).
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines;
        self
    }

    /// The same launch, its group given `grace` between SIGTERM and SIGKILL when stopped.
    pub fn grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }
}

/// A started child: its input and output for whoever speaks to it, and its [`Life`].
#[derive(Debug)]
pub struct Launched {
    /// Its standard input.
    pub stdin: ChildStdin,
    /// Its standard output.
    pub stdout: ChildStdout,
    /// Its life: awaited for its end, and its group killed when dropped.
    pub life: Life,
}

/// A started child's life. Awaiting [`Life::run`] gives its end, its own or asked for; dropping
/// it (or the future of `run`) kills its whole group at once.
#[derive(Debug)]
pub struct Life {
    child: Child,
    group: Group,
    stderr: Option<ChildStderr>,
    lines: Lines,
    grace: Duration,
    program: String,
    busy: u32,
}

/// How a child's life ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// How its leader ended.
    pub exit: Exit,
    /// It was stopped because it was asked to be, not on its own.
    pub stopped: bool,
    /// The last lines of its error output.
    pub stderr: String,
}

/// Starts `launch` with its input and output piped; a program the system says is busy, as one
/// just written can be for a moment, is tried again a few times within 200 ms (`spawn.rs`).
///
/// # Errors
/// [`ProcessError`] when it does not start.
pub async fn launch(launch: &Launch) -> Result<Launched, ProcessError> {
    crate::signals::children_get_default_signals();
    let program = || launch.program.name();
    let mut command = launch.program.command();
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(if launch.lines > 0 {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let Spawned { mut child, busy } = spawn(&mut command, &program()).await?;
    let group = Group::of(&child).ok_or_else(|| ProcessError::NoId { program: program() })?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(ProcessError::NoId { program: program() });
    };
    let stderr = child.stderr.take();
    let life = Life {
        child,
        group,
        stderr,
        lines: Lines::new(launch.lines),
        grace: launch.grace,
        program: program(),
        busy,
    };
    Ok(Launched {
        stdin,
        stdout,
        life,
    })
}

/// What woke a life up.
enum Woke {
    Ended(io::Result<ExitStatus>),
    Asked,
    Said(io::Result<usize>),
}

async fn read_some(pipe: &mut Option<ChildStderr>, chunk: &mut [u8]) -> io::Result<usize> {
    match pipe {
        Some(pipe) => pipe.read(chunk).await,
        None => std::future::pending().await,
    }
}

impl Life {
    /// The child's process id (its group's), for the log.
    #[must_use]
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    /// How many of its tries found its program busy before it started (0 nearly always), for
    /// the log: a program written a moment before it ran.
    #[must_use]
    pub fn busy(&self) -> u32 {
        self.busy
    }

    /// Waits for the child to end, keeping its error output's last lines. When it ends on its
    /// own, what it left in its group is stopped too; when `stop` comes first, its group is
    /// stopped (SIGTERM, SIGKILL after the grace). Every wake is an event: an exit, a line, the
    /// stop; the only timer is the grace's one deadline.
    ///
    /// # Errors
    /// [`ProcessError::Wait`] when waiting for it fails.
    pub async fn run(mut self, stop: impl Future<Output = ()>) -> Result<Finished, ProcessError> {
        let mut stop = pin!(stop);
        let mut chunk = vec![0_u8; 8 * 1024];
        let stopped = loop {
            let woke = tokio::select! {
                status = self.child.wait() => Woke::Ended(status),
                () = &mut stop => Woke::Asked,
                read = read_some(&mut self.stderr, &mut chunk) => Woke::Said(read),
            };
            match woke {
                Woke::Ended(status) => break Some(status),
                Woke::Asked => break None,
                Woke::Said(Ok(read)) if read > 0 => {
                    self.lines.push(chunk.get(..read).unwrap_or_default());
                }
                // Its error output is over (or unreadable): the exit or the stop still come.
                Woke::Said(_) => self.stderr = None,
            }
        };
        let (exit, asked) = if let Some(status) = stopped {
            let status = status.map_err(|source| ProcessError::Wait {
                program: self.program.clone(),
                source,
            })?;
            // What it left in its group goes with it.
            self.group
                .stop(std::future::ready(Ok(status)), self.grace)
                .await;
            (Exit::from(status), false)
        } else {
            let status = self.group.stop(self.child.wait(), self.grace).await;
            let status = status.or_else(|| self.child.try_wait().ok().flatten());
            let killed = Exit::Signal(Signal::KILL.as_raw());
            (status.map_or(killed, Exit::from), true)
        };
        self.drain(&mut chunk).await;
        Ok(Finished {
            exit,
            stopped: asked,
            stderr: self.lines.text(),
        })
    }

    /// The rest of the error output, now that the group is gone, until it ends or the grace is
    /// over (a member that left the group may hold it open).
    async fn drain(&mut self, chunk: &mut [u8]) {
        let Some(mut pipe) = self.stderr.take() else {
            return;
        };
        let until = Instant::now()
            .checked_add(self.grace)
            .unwrap_or_else(Instant::now);
        let lines = &mut self.lines;
        let _rest = timeout_at(until, async {
            while let Ok(read) = pipe.read(chunk).await {
                let Some(said) = chunk.get(..read).filter(|said| !said.is_empty()) else {
                    break;
                };
                lines.push(said);
            }
        })
        .await;
    }
}

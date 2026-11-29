//! A program started on purpose to outlive its starter: the daemon's own `serve`, which
//! `localixd acp` starts when none runs. It is the one exception to "nothing started outlives its
//! owner", and it is narrow: no input, its error output in the file it is given, its output a
//! pipe its starter reads one line of, its handle never killing it. It heads a process group of
//! its own (std's `process_group`, P5), so a signal to the editor's group, or to a terminal's
//! foreground group, does not reach it. A child that ends while its starter still runs is reaped
//! by the runtime once its handle is dropped.

use std::fs::File;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, ChildStdout};

use crate::{ProcessError, Program};

/// The most of its first line a detached program is read: a line is a few words.
const LINE_BYTES: u64 = 4096;

/// A program started detached, its output not read yet.
#[derive(Debug)]
pub struct Detached {
    program: String,
    /// Kept so the runtime reaps it should it end while this process runs.
    _child: Child,
    stdout: ChildStdout,
}

/// What a detached program said first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstLine {
    /// One line, its end cut.
    Said(String),
    /// Its output closed with nothing said: it ended, or closed it.
    Closed,
    /// Nothing within the deadline.
    Late,
}

/// Starts `program` detached: no input, its output piped, its error output into `errors`.
///
/// # Errors
/// [`ProcessError::Start`] when it cannot start; [`ProcessError::Read`] when its output is not a
/// pipe.
pub async fn detach(program: &Program, errors: File) -> Result<Detached, ProcessError> {
    let name = program.name();
    let mut command = program.command();
    command
        .kill_on_drop(false)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(errors));
    let mut child = crate::spawn::spawn(&mut command, &name).await?.child;
    let stdout = child.stdout.take().ok_or_else(|| ProcessError::Read {
        program: name.clone(),
        source: std::io::Error::other("no output pipe"),
    })?;
    Ok(Detached {
        program: name,
        _child: child,
        stdout,
    })
}

impl Detached {
    /// Waits for its first line, at most `within` (one deadline, E5).
    ///
    /// # Errors
    /// [`ProcessError::Read`] when its output cannot be read.
    pub async fn first_line(self, within: Duration) -> Result<FirstLine, ProcessError> {
        let mut line = String::with_capacity(128);
        let mut reader = BufReader::new(tokio::io::AsyncReadExt::take(self.stdout, LINE_BYTES));
        match tokio::time::timeout(within, reader.read_line(&mut line)).await {
            Err(_late) => Ok(FirstLine::Late),
            Ok(Ok(0)) => Ok(FirstLine::Closed),
            Ok(Ok(_)) => Ok(FirstLine::Said(line.trim_end().to_owned())),
            Ok(Err(source)) => Err(ProcessError::Read {
                program: self.program,
                source,
            }),
        }
    }
}

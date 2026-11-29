//! `localixd stop`: ends the `serve` of this folder as SIGTERM does (its harnesses stopped, the
//! store flushed, its clients closed; their bridging `acp` exit 0). Who holds the socket is read
//! from the pid its claim wrote (`daemon.pid`, 0600, S4), trusted only while that daemon answers
//! on the socket, so a pid the system gave to another process since is never signalled. The end
//! is an event: a connection opened before the signal closes when the daemon exits, waited for
//! with one deadline (E5). Nothing running is not an error.

use std::process::ExitCode;
use std::time::Duration;

use futures::StreamExt as _;
use localixd_transport::{CLIENT_MESSAGE_BYTES, Holder, Socket};
use rustix::process::{Pid, Signal, kill_process};

use crate::boot::{self, BootError};

/// How long a `serve` may take to end: its harnesses' stop grace and its clients' flush, with room.
const STOP_WITHIN: Duration = Duration::from_secs(30);

/// Why `stop` could not stop it.
#[derive(Debug, thiserror::Error)]
enum StopError {
    #[error(transparent)]
    Boot(#[from] BootError),
    #[error(transparent)]
    Transport(#[from] localixd_transport::TransportError),
    #[error("a serve answers on {0} but its pid is unknown")]
    NoPid(String),
    #[error("pid {pid}: {source}")]
    Signal {
        pid: u32,
        #[source]
        source: std::io::Error,
    },
    #[error("serve (pid {0}) did not end within {STOP_WITHIN:?}")]
    Late(u32),
    #[error("the runtime: {0}")]
    Runtime(#[source] std::io::Error),
}

/// Runs `localixd stop`; its exit code.
pub fn run() -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(StopError::Runtime);
    let outcome = runtime.and_then(|runtime| runtime.block_on(stop()));
    let (text, code) = match outcome {
        Ok(Some(pid)) => (format!("localixd stopped (pid {pid})\n"), ExitCode::SUCCESS),
        Ok(None) => ("localixd is not running\n".to_owned(), ExitCode::SUCCESS),
        Err(error) => (format!("localixd: {error}\n"), ExitCode::from(1)),
    };
    let said = if code == ExitCode::SUCCESS {
        std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes())
    } else {
        std::io::Write::write_all(&mut std::io::stderr(), text.as_bytes())
    };
    drop(said);
    code
}

/// Stops the `serve` that holds the folder's socket; the pid it had, none when none ran.
async fn stop() -> Result<Option<u32>, StopError> {
    let env = std::env::vars().collect();
    let home = boot::home(&env)?;
    let socket = home.join("daemon.sock");
    let Some(Holder { pid }) = Socket::holder(&socket).await? else {
        return Ok(None);
    };
    let pid = pid.ok_or_else(|| StopError::NoPid(socket.display().to_string()))?;
    // Opened before the signal: its end is the daemon's.
    let (_to_daemon, mut from_daemon) = Socket::connect(&socket, CLIENT_MESSAGE_BYTES).await?;
    let target = i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| StopError::NoPid(socket.display().to_string()))?;
    kill_process(target, Signal::TERM).map_err(|error| StopError::Signal {
        pid,
        source: error.into(),
    })?;
    let ended = tokio::time::timeout(STOP_WITHIN, async {
        while let Some(Ok(_line)) = from_daemon.next().await {}
    });
    ended.await.map_err(|_late| StopError::Late(pid))?;
    Ok(Some(pid))
}

//! A harness that misbehaves on purpose, for the daemon's fault tests (TypeScript
//! `fault-agent-main.ts`). `FAULT` says how:
//!
//! - `hang`: reads its input and never answers, `initialize` included;
//! - `garbage`: writes a line that is not JSON, then one over the daemon's 64 MiB limit, then hangs;
//! - `exit`: exits 0 at once;
//! - `stderr`: writes 32 MiB to stderr, then is the fake agent (a `crash` prompt exits mid-turn);
//! - `grandchild`: starts a `sleep` that writes its pid to `FAULT_PID_FILE`, then is the fake agent;
//! - anything else: the fake agent, whose `crash` prompt exits mid-turn.

use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// What the process does after its fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// It is the fake agent.
    Serve,
    /// It ends now, exiting 0.
    Exit,
}

/// Plays the fault `FAULT` names; `pid_file` is `FAULT_PID_FILE`.
///
/// # Errors
/// A write or the `sleep` failed.
pub async fn play(fault: &str, pid_file: Option<&str>) -> Result<After, String> {
    let failed = |error: std::io::Error| error.to_string();
    match fault {
        "hang" => {
            hang().await;
            Ok(After::Exit)
        }
        "garbage" => {
            let mut out = tokio::io::stdout();
            out.write_all(b"this is not JSON\n").await.map_err(failed)?;
            let mib = vec![b'x'; 1024 * 1024];
            for _ in 0..65 {
                out.write_all(&mib).await.map_err(failed)?;
            }
            out.write_all(b"\n").await.map_err(failed)?;
            out.flush().await.map_err(failed)?;
            hang().await;
            Ok(After::Exit)
        }
        "exit" => Ok(After::Exit),
        "stderr" => {
            noise(tokio::io::stderr()).await.map_err(failed)?;
            Ok(After::Serve)
        }
        "grandchild" => {
            let child = std::process::Command::new("/bin/sleep")
                .arg("600")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(failed)?;
            if let Some(path) = pid_file {
                tokio::fs::write(path, child.id().to_string())
                    .await
                    .map_err(failed)?;
            }
            // Left running on purpose: the daemon must reap the harness's whole process group.
            drop(child);
            Ok(After::Serve)
        }
        _ => Ok(After::Serve),
    }
}

/// Reads the input and drops it until it ends.
async fn hang() {
    let mut input = tokio::io::stdin();
    let mut buffer = vec![0; 64 * 1024];
    while matches!(input.read(&mut buffer).await, Ok(read) if read > 0) {}
}

/// 32 MiB of `noise ` lines.
async fn noise(mut out: impl AsyncWrite + Unpin) -> std::io::Result<()> {
    let mut line = "noise ".repeat(170);
    line.push('\n');
    let mut written = 0;
    while written < 32 * 1024 * 1024 {
        out.write_all(line.as_bytes()).await?;
        written += line.len();
    }
    out.flush().await
}

//! What the tests start: `/bin/sh -c <script>` with a `PATH` and nothing else, and the one
//! event that proves a group gone: a pipe every member holds reaches its end only when the last
//! of them has died, so no test asks the system on a period whether a process is still there.

use std::time::Duration;

use localixd_process::Program;
use tokio::io::{AsyncRead, AsyncReadExt};

/// `script` run by `/bin/sh`, with only a `PATH`.
pub(crate) fn sh(script: &str) -> Program {
    Program::new("/bin/sh")
        .args(["-c", script])
        .env([("PATH", "/usr/bin:/bin")])
}

/// Whether `pipe` reaches its end within `limit`: every process holding it has ended.
pub(crate) async fn closes_within(mut pipe: impl AsyncRead + Unpin, limit: Duration) -> bool {
    let mut rest = Vec::new();
    tokio::time::timeout(limit, pipe.read_to_end(&mut rest))
        .await
        .is_ok_and(|read| read.is_ok())
}

/// Reads `pipe` up to its first line, which the script writes once its children run.
pub(crate) async fn first_line(pipe: &mut (impl AsyncRead + Unpin)) -> String {
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    while pipe.read(&mut byte).await.unwrap() == 1 && byte[0] != b'\n' {
        line.push(byte[0]);
    }
    String::from_utf8(line).unwrap()
}

/// A long time for a group to go: far past any grace here, far short of the 300 s sleeps.
pub(crate) const GONE: Duration = Duration::from_secs(10);

//! The daemon as a person runs it for the link: `localixd serve` in a [`Home`], stopped with
//! SIGTERM when dropped, and its one-shot commands (`link <code> --service <relay>`, `devices
//! revoke <id>`, `identity`, `link --status`) run to their end with what they printed.

use crate::{Failure, Home};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

/// How long `serve` may take to answer on its socket, and a one-shot command to end.
const WITHIN: Duration = Duration::from_secs(30);

/// A running `localixd serve`.
#[derive(Debug)]
pub struct Serve {
    child: Option<Child>,
    log: PathBuf,
}

impl Serve {
    /// Starts `serve` of the daemon at `binary` in `home` and waits until it answers on its Unix socket.
    ///
    /// # Errors
    /// A [`Failure`] when it does not start, or its socket does not appear in time.
    pub fn start(binary: &Path, home: &Home) -> Result<Self, Failure> {
        let log = home.path().join("serve.log");
        let stderr =
            std::fs::File::create(&log).map_err(|error| Failure(format!("serve log: {error}")))?;
        let child = command(binary, home)
            .arg("serve")
            .env("LOCALIXD_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map_err(|error| Failure(format!("serve did not start: {error}")))?;
        let serve = Self {
            child: Some(child),
            log,
        };
        let socket = home.path().join("daemon.sock");
        if eventually(WITHIN, || socket.exists()) {
            Ok(serve)
        } else {
            Err(serve.failed("its socket did not appear"))
        }
    }

    /// A failure that quotes the end of what `serve` logged.
    #[must_use]
    pub fn failed(&self, why: &str) -> Failure {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(6).collect();
        Failure(format!("serve: {why}; log: {tail:?}"))
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let pid = child.id().to_string();
        if let Err(error) = Command::new("kill").args(["-TERM", &pid]).status() {
            eprintln!("conformance: kill -TERM {pid}: {error}");
        }
        let (done, exited) = sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("serve-wait".into())
            .spawn(move || {
                let _nobody_waits = done.send(child.wait().is_ok());
            });
        if spawned.is_ok() && exited.recv_timeout(Duration::from_secs(10)).is_ok() {
            return;
        }
        eprintln!("conformance: serve {pid} ignored SIGTERM; killed");
        if let Err(error) = Command::new("kill").args(["-9", &pid]).status() {
            eprintln!("conformance: kill -9 {pid}: {error}");
        }
    }
}

/// What a one-shot command printed and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// Its exit code; `None` when a signal ended it.
    pub code: Option<i32>,
    /// What it wrote to stdout.
    pub stdout: String,
    /// What it wrote to stderr.
    pub stderr: String,
}

/// Runs `localixd <args>` (the daemon at `binary`) in `home` to its end.
///
/// # Errors
/// A [`Failure`] when it does not start or has not ended within 30 s (it is then killed).
pub fn run(binary: &Path, home: &Home, args: &[&str]) -> Result<Ran, Failure> {
    let child = command(binary, home)
        .args(args)
        .env("LOCALIXD_LOG", "warn")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Failure(format!("{args:?} did not start: {error}")))?;
    let pid = child.id().to_string();
    let (done, ended) = sync_channel(1);
    std::thread::Builder::new()
        .name("command-wait".into())
        .spawn(move || {
            let _nobody_waits = done.send(child.wait_with_output());
        })
        .map_err(|error| Failure(format!("waiter: {error}")))?;
    let Ok(output) = ended.recv_timeout(WITHIN) else {
        let _gone = Command::new("kill").args(["-9", &pid]).status();
        return Err(Failure(format!("{args:?} did not end in {WITHIN:?}")));
    };
    let output = output.map_err(|error| Failure(format!("{args:?}: {error}")))?;
    Ok(Ran {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Writes `[link] url` in `daemon.toml` (the socket kept on) and `link.token` (0600), as
/// `localixd link` leaves them, for a case that does not pair.
///
/// # Errors
/// A [`Failure`] naming the file that could not be written.
pub fn write_link(home: &Home, url: &str, token: &str) -> Result<(), Failure> {
    let toml = format!("[listen]\nsocket = true\n\n[link]\nurl = \"{url}\"\n");
    let settings = home.path().join("daemon.toml");
    std::fs::write(&settings, toml)
        .map_err(|error| Failure(format!("{}: {error}", settings.display())))?;
    let file = home.path().join("link.token");
    std::fs::write(&file, format!("{token}\n"))
        .and_then(|()| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)))
        .map_err(|error| Failure(format!("{}: {error}", file.display())))
}

/// `link.status.json` as `serve` last wrote it, if it reads as JSON.
#[must_use]
pub fn link_status(home: &Home) -> Option<Value> {
    let text = std::fs::read_to_string(home.path().join("link.status.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether `holds` came true within `within`, asked every 50 ms: for a file another process
/// writes, of which this process hears no event.
#[must_use]
pub fn eventually(within: Duration, mut holds: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if holds() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::park_timeout(Duration::from_millis(50));
    }
}

/// The daemon at `binary`, in `home`, with the conformance suite's environment.
fn command(binary: &Path, home: &Home) -> Command {
    let mut command = Command::new(binary);
    let mut path = home.bin().as_os_str().to_owned();
    if let Some(rest) = std::env::var_os("PATH") {
        path.push(":");
        path.push(rest);
    }
    command
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .env_remove("LOCALIXD_SERVICE")
        .env("PATH", path);
    command
}

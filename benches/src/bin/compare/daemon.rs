//! The daemon under measurement: started as `localixd acp --embedded` in a
//! [`Home`], spoken to as a client speaks to it (ACP v2, one JSON message per line on stdio),
//! with its resident memory and CPU time read from the system (`ps`), as from outside.

use crate::Failure;
use crate::home::Home;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

/// How long one answer may take before the run fails: far longer than any answer takes, so a
/// failure is a missing answer, never a slow machine.
const ANSWER_WITHIN: Duration = Duration::from_secs(120);

/// How long a daemon may take to exit once its client closed stdin.
const EXIT_WITHIN: Duration = Duration::from_secs(20);

/// The messages a reader may hold before it waits for the bench to take them (bounded, S6).
const QUEUE: usize = 1 << 16;

/// What the system says of the daemon's process at one moment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Resident memory, in kibibytes.
    pub(crate) rss_kb: u64,
    /// CPU time used since it started (user and system), in milliseconds.
    pub(crate) cpu_ms: u64,
}

/// A running daemon and the client's side of its conversation.
pub(crate) struct Daemon {
    child: Option<Child>,
    pid: u32,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    next_id: u64,
    log: std::path::PathBuf,
}

impl Daemon {
    /// Starts `command` (the daemon's program and any arguments before `acp`) in `home`, and
    /// gives it with the moment it was spawned.
    pub(crate) fn spawn(command: &[OsString], home: &Home) -> Result<(Self, Instant), Failure> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| Failure::new("no daemon command"))?;
        let log = home.root().join("daemon.log");
        let stderr = std::fs::File::create(&log).map_err(|e| Failure::io("daemon log", &e))?;
        let started = Instant::now();
        let mut child = Command::new(program)
            .args(args)
            .args(["acp", "--embedded"])
            .env("LOCALIXD_HOME", home.daemon())
            .env(
                "LOCALIXD_LOG",
                std::env::var("LOCALIXD_LOG").unwrap_or_else(|_unset| "warn".to_owned()),
            )
            .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|e| Failure::io("the daemon did not start", &e))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Failure::new("no stdout"))?;
        let (send, lines) = sync_channel(QUEUE);
        std::thread::Builder::new()
            .name("daemon-stdout".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    // A line that is not JSON is the daemon's fault; the bench's wait then
                    // fails on the message it never got.
                    let Ok(message) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if send.send(message).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| Failure::io("reader thread", &e))?;
        let stdin = child.stdin.take();
        let daemon = Self {
            pid: child.id(),
            child: Some(child),
            stdin,
            lines,
            next_id: 1,
            log,
        };
        Ok((daemon, started))
    }

    /// The daemon's process id.
    pub(crate) const fn pid(&self) -> u32 {
        self.pid
    }

    /// Sends a request and gives its id; the answer is waited for with [`Daemon::answer`].
    pub(crate) fn send(&mut self, method: &str, params: &Value) -> Result<u64, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| Failure::new("stdin closed"))?;
        writeln!(stdin, "{message}").map_err(|e| self.ended(&e.to_string()))?;
        Ok(id)
    }

    /// Sends a request and waits for its answer, which must be a result.
    pub(crate) fn request(&mut self, method: &str, params: &Value) -> Result<Value, Failure> {
        let id = self.send(method, params)?;
        self.answer(id, method)
    }

    /// Waits for the answer to request `id`; an error answer fails the run.
    pub(crate) fn answer(&mut self, id: u64, method: &str) -> Result<Value, Failure> {
        let answer = self
            .wait(|message| message.get("id") == Some(&json!(id)))
            .map_err(|f| f.during(method))?;
        match answer.get("result") {
            Some(result) => Ok(result.clone()),
            None => Err(Failure::new(format!("{method} failed: {answer}"))),
        }
    }

    /// Waits for the next message `wanted` takes; the ones before it are dropped.
    pub(crate) fn wait(
        &mut self,
        mut wanted: impl FnMut(&Value) -> bool,
    ) -> Result<Value, Failure> {
        loop {
            match self.lines.recv_timeout(ANSWER_WITHIN) {
                Ok(message) if wanted(&message) => return Ok(message),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Err(self.ended("no answer in time")),
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended("stdout closed")),
            }
        }
    }

    /// Lets `span` pass with nothing asked of the daemon, and gives the messages it sent
    /// meanwhile, each by its method (an idle daemon sends none).
    pub(crate) fn quiet(&mut self, span: Duration) -> Result<Vec<String>, Failure> {
        let until = Instant::now() + span;
        let mut heard = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(heard);
            }
            match self.lines.recv_timeout(left) {
                Ok(message) => heard.push(message["method"].as_str().unwrap_or("?").to_owned()),
                Err(RecvTimeoutError::Timeout) => return Ok(heard),
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended("stdout closed")),
            }
        }
    }

    /// The daemon's resident memory and CPU time now, as `ps` reads them.
    pub(crate) fn sample(&self) -> Result<Sample, Failure> {
        let out = Command::new("ps")
            .args(["-o", "rss=,time=", "-p", &self.pid().to_string()])
            .output()
            .map_err(|e| Failure::io("ps", &e))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut fields = text.split_whitespace();
        let rss_kb = fields
            .next()
            .and_then(|field| field.parse().ok())
            .ok_or_else(|| self.ended("ps read no memory: the daemon is gone"))?;
        let cpu_ms = fields
            .next()
            .and_then(cpu_millis)
            .ok_or_else(|| Failure::new(format!("ps read no CPU time: {text}")))?;
        Ok(Sample { rss_kb, cpu_ms })
    }

    /// A failure that says what the daemon wrote on stderr last.
    fn ended(&self, why: &str) -> Failure {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(5).collect();
        Failure::new(format!("daemon {}: {why}; stderr: {tail:?}", self.pid))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Closing stdin is how a client ends `acp`: the daemon stops its harnesses and exits.
        // One still running after `EXIT_WITHIN` is killed: a bench never leaves a daemon behind.
        drop(self.stdin.take());
        let Some(mut child) = self.child.take() else {
            return;
        };
        let (done, exited) = sync_channel(1);
        let waiting = std::thread::Builder::new()
            .name("daemon-wait".into())
            .spawn(move || {
                // A closed channel means the drop gave up waiting: nothing to tell.
                let _nobody_waits = done.send(child.wait().is_ok());
            });
        if waiting.is_ok() && exited.recv_timeout(EXIT_WITHIN).is_ok() {
            return;
        }
        // The daemon did not end; the run's figures stand, and the process is ended for it.
        let _killed = Command::new("kill")
            .args(["-9", &self.pid.to_string()])
            .status();
    }
}

/// `ps`'s `time` (`[hh:]mm:ss.cc`) in milliseconds.
fn cpu_millis(field: &str) -> Option<u64> {
    let (rest, hundredths) = field.split_once('.')?;
    let mut seconds: u64 = 0;
    for part in rest.split(':') {
        seconds = seconds.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    let hundredths: u64 = hundredths.parse().ok()?;
    seconds.checked_mul(1000)?.checked_add(hundredths * 10)
}

#[cfg(test)]
mod tests {
    use super::cpu_millis;

    #[test]
    fn ps_time_reads_as_milliseconds() {
        assert_eq!(cpu_millis("0:00.01"), Some(10));
        assert_eq!(cpu_millis("1:02.50"), Some(62_500));
        assert_eq!(cpu_millis("1:00:00.00"), Some(3_600_000));
        assert_eq!(cpu_millis("nope"), None);
    }
}

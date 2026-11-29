//! What the auto-start cases share: the daemon run in a test's own folder, a client of `acp` on
//! its stdio, and [`Stopper`], which stops whatever `serve` the case started in that folder when
//! it is dropped, however the case ended (test-fixture-raii): no case leaves a process running.

use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use localixd_conformance::Home;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// Far longer than any answer takes: a failure is a missing answer, never a slow machine.
pub(crate) const WITHIN: Duration = Duration::from_secs(30);

/// The daemon at `program` in `home`, with the suite's environment: no registry, an info log, a
/// login shell that answers at once.
pub(crate) fn localixd_at(program: &Path, home: &Home, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "info")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .env("SHELL", "/bin/sh")
        .env_remove("LOCALIXD_LOG_FILE")
        .env_remove("LOCALIXD_SERVICE")
        .kill_on_drop(true);
    command
}

/// The daemon this suite builds, in `home`.
pub(crate) fn localixd(home: &Home, args: &[&str]) -> Command {
    localixd_at(Path::new(env!("CARGO_BIN_EXE_localixd")), home, args)
}

/// The pid the folder's `serve` wrote when it claimed the socket.
pub(crate) fn serve_pid(home: &Home) -> Option<u32> {
    let text = std::fs::read_to_string(home.path().join("daemon.pid")).ok()?;
    text.trim().parse().ok()
}

/// What the detached `serve` logged.
pub(crate) fn daemon_log(home: &Home) -> String {
    std::fs::read_to_string(home.path().join("daemon.log")).unwrap_or_default()
}

/// Stops the `serve` of a folder when dropped: `localixd stop`, then SIGKILL to the pid it wrote
/// should that fail.
pub(crate) struct Stopper<'a>(pub &'a Home);

impl Drop for Stopper<'_> {
    #[expect(
        clippy::print_stderr,
        reason = "a drop cannot fail the case: a serve that had to be killed is said here"
    )]
    fn drop(&mut self) {
        let stopped = std::process::Command::new(env!("CARGO_BIN_EXE_localixd"))
            .arg("stop")
            .env("LOCALIXD_HOME", self.0.path())
            .stdout(Stdio::null())
            .status();
        if stopped.is_ok_and(|status| status.success()) {
            return;
        }
        if let Some(pid) = serve_pid(self.0) {
            eprintln!("autostart: localixd stop failed; killing serve {pid}");
            let _gone = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status();
        }
    }
}

/// A client of `localixd acp` on its stdio, its log in the folder.
pub(crate) struct Client {
    pub(crate) child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
    next: u64,
    /// Every notification read on the way to an answer.
    pub(crate) notes: Vec<Value>,
    pub(crate) log: PathBuf,
}

impl Client {
    /// `acp` from `command`, its log in `home` as `<name>.log`.
    pub(crate) fn start(mut command: Command, home: &Home, name: &str) -> Self {
        let log = home.path().join(format!("{name}.log"));
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()).lines(),
            child,
            next: 0,
            notes: Vec::new(),
            log,
        }
    }

    pub(crate) async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let request =
            json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        let input = self.input.as_mut().unwrap();
        input
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        self.next
    }

    /// The next message `wanted` takes, keeping every notification read on the way.
    pub(crate) async fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = tokio::time::timeout(WITHIN, self.output.next_line()).await;
            let line = line
                .unwrap()
                .unwrap()
                .expect("acp ended before the message came");
            let message: Value = serde_json::from_str(&line).unwrap();
            if wanted(&message) {
                return message;
            }
            if message.get("id").is_none() {
                self.notes.push(message);
            }
        }
    }

    pub(crate) async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        let answer = self.until(|message| message["id"] == id && message.get("method").is_none());
        let answer = answer.await;
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    pub(crate) async fn initialize(&mut self) -> Value {
        let params = json!({ "protocolVersion": 2,
            "capabilities": { "_meta": localixd_contracts::meta::advertisement() },
            "info": { "name": "autostart-test", "version": "0" } });
        self.call("initialize", params).await
    }

    /// Waits for the session's `state_update` saying `idle`.
    pub(crate) async fn idle(&mut self) -> Value {
        self.until(|message| {
            message["params"]["update"]["sessionUpdate"] == "state_update"
                && message["params"]["update"]["state"] == "idle"
        })
        .await
    }

    /// Whether a text chunk `text` was read.
    pub(crate) fn said(&self, text: &str) -> bool {
        self.notes.iter().any(|note| {
            note["params"]["update"]["sessionUpdate"] == "agent_message_chunk"
                && note["params"]["update"]["content"]["text"] == text
        })
    }

    /// Closes its input and waits for it to end.
    pub(crate) async fn leave(mut self) -> ExitStatus {
        drop(self.input.take());
        self.wait().await
    }

    /// Waits for it to end, input open or not.
    pub(crate) async fn wait(&mut self) -> ExitStatus {
        tokio::time::timeout(WITHIN, self.child.wait())
            .await
            .unwrap()
            .unwrap()
    }

    /// What it logged.
    pub(crate) fn logged(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

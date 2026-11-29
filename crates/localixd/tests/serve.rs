//! `localixd serve` as a person runs it (path (a) of wave 2, V3's transports in turn): the Unix
//! socket is ACP over WebSocket, `initialize` is answered as on stdio, a `session/new` reaches the
//! harness (the test kit's `fake-agent`, a real process) and its answer comes back under the
//! daemon's id; `localixd acp` carries its stdio to the running `serve`; SIGTERM ends it with
//! exit 0 and its socket gone. Rust only: the same answers are the conformance suite's.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::process::Stdio;
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_conformance::Home;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::Command;

/// Far longer than any answer takes: a failure is a missing answer, never a slow machine.
const WITHIN: Duration = Duration::from_secs(20);

fn daemon(home: &Home, command: &str) -> Command {
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_localixd"));
    daemon
        .arg(command)
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "info")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .kill_on_drop(true);
    daemon
}

fn initialize(id: u64) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "method": "initialize",
            "params": { "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "serve-test", "version": "0" } } })
    .to_string()
}

/// The next message with `id`, skipping notifications.
async fn answer_to(lines: &mut localixd_transport::LineStream, id: u64) -> Value {
    loop {
        let line = tokio::time::timeout(WITHIN, lines.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let message: Value = serde_json::from_str(&line).unwrap();
        if message["id"] == id {
            return message;
        }
    }
}

/// The daemon's log, read as it is written.
type LogLines = tokio::io::Lines<BufReader<tokio::process::ChildStderr>>;

/// Reads the log until a line names `event`.
async fn logged(log: &mut LogLines, event: &str) {
    let named = format!("\"{event}\"");
    let seen = tokio::time::timeout(WITHIN, async {
        while let Some(line) = log.next_line().await.unwrap() {
            if line.contains(&named) {
                return;
            }
        }
        panic!("serve ended before it logged {event}");
    });
    seen.await.unwrap();
}

/// `serve` started in `home`, once it says it listens, and its log.
async fn serve(home: &Home) -> (tokio::process::Child, LogLines) {
    let mut serve = daemon(home, "serve")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(serve.stderr.take().unwrap()).lines();
    logged(&mut log, "socket.listening").await;
    (serve, log)
}

/// `acp` with a `serve` running carries its stdio there: the same daemon answers.
async fn bridged_initialize(home: &Home) {
    let mut bridged = daemon(home, "acp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = bridged.stdin.take().unwrap();
    stdin
        .write_all(format!("{}\n", initialize(7)).as_bytes())
        .await
        .unwrap();
    let mut stdout = BufReader::new(bridged.stdout.take().unwrap()).lines();
    let line = tokio::time::timeout(WITHIN, stdout.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let answer: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["id"], 7);
    assert_eq!(
        answer["result"]["_meta"]["ai.localix/daemon"]["harnesses"][0]["id"],
        "fake"
    );
    drop(stdin);
    assert!(
        tokio::time::timeout(WITHIN, bridged.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serve_answers_on_its_socket_and_carries_a_session_to_the_harness() {
    let home = Home::new();
    let (mut serve, mut log) = serve(&home).await;
    let socket = home.path().join("daemon.sock");

    let (mut to_daemon, mut from_daemon) =
        localixd_transport::Socket::connect(&socket, localixd_transport::CLIENT_MESSAGE_BYTES)
            .await
            .unwrap();
    to_daemon.send(initialize(1)).await.unwrap();
    let initialized = answer_to(&mut from_daemon, 1).await;
    assert_eq!(initialized["result"]["protocolVersion"], 2, "{initialized}");
    assert_eq!(
        initialized["result"]["_meta"]["ai.localix/daemon"]["access"]["device"],
        "local"
    );

    let cwd = home.work().display().to_string();
    let new = json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": { "cwd": cwd, "mcpServers": [] } });
    to_daemon.send(new.to_string()).await.unwrap();
    let made = answer_to(&mut from_daemon, 2).await;
    let session = made["result"]["sessionId"]
        .as_str()
        .unwrap_or_else(|| panic!("no session: {made}"));
    assert_eq!(session.len(), 36, "the store's own id: {made}");
    assert_eq!(
        made["result"]["_meta"]["ai.localix/harness"],
        json!({ "id": "fake", "name": "Fake" })
    );

    bridged_initialize(&home).await;

    // `access.toml` changed while serve runs: the open connection's next call is decided by it.
    std::fs::write(
        home.path().join("access.toml"),
        "[devices.local]\nprofile = \"viewer\"\n",
    )
    .unwrap();
    logged(&mut log, "access.grants").await;
    let again = json!({ "jsonrpc": "2.0", "id": 3, "method": "session/new", "params": { "cwd": home.work().display().to_string(), "mcpServers": [] } });
    to_daemon.send(again.to_string()).await.unwrap();
    let refused = answer_to(&mut from_daemon, 3).await;
    assert_eq!(
        refused["error"]["data"]["reason"], "not-granted",
        "{refused}"
    );

    // Each connection let in is in `access.log`, and `devices list` says when `local` was seen.
    let access = std::fs::read_to_string(home.path().join("access.log")).unwrap();
    let connects = access
        .lines()
        .filter(|line| line.contains(r#""event":"connect","device":"local","via":"socket"}"#))
        .count();
    assert_eq!(connects, 2, "{access}");
    let listed = daemon(&home, "devices").arg("list").output().await.unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(!listed.trim_end().ends_with(" -"), "{listed}");

    let pid = serve.id().unwrap().to_string();
    assert!(
        Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .await
            .unwrap()
            .success()
    );
    let ended = tokio::time::timeout(WITHIN, serve.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(ended.success(), "{ended:?}");
    assert!(!socket.exists(), "the socket is removed when serve ends");
}

/// With `LOCALIXD_LOG_FILE`, the log is that file (0600), one JSON line per event with its moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serve_logs_to_the_file_it_is_given() {
    let home = Home::new();
    let file = home.path().join("daemon.log");
    let mut serve = daemon(&home, "serve")
        .env("LOCALIXD_LOG_FILE", &file)
        .spawn()
        .unwrap();
    let socket = home.path().join("daemon.sock");
    tokio::time::timeout(WITHIN, async {
        while localixd_transport::Socket::connect(&socket, 1024)
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let pid = serve.id().unwrap().to_string();
    Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .await
        .unwrap();
    tokio::time::timeout(WITHIN, serve.wait())
        .await
        .unwrap()
        .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let listening: Value = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|line| line["event"] == "socket.listening")
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(listening["level"], "info");
    assert!(
        listening["at"].as_str().unwrap().ends_with('Z'),
        "{listening}"
    );
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

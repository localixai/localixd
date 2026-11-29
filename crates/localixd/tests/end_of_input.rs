//! End of input (ACP's stdio transport, "Shutdown": the client closes the agent's stdin to end the
//! connection, and the agent exits once it has finished or stopped its work; D3: no request is
//! dropped unanswered). `localixd acp --embedded` answers every request it read before its input
//! closed, then ends; a turn in flight then fails as its harness ends with the daemon (D6), and that
//! failure is answered too. `localixd acp` carrying its stdio to a running `serve` delivers the
//! answers already on their way before it exits.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::process::Stdio;
use std::time::Duration;

use localixd_conformance::Home;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, Command};

/// Far longer than any step takes (a harness's stop is a few seconds' grace at most): a failure is
/// a missing answer, never a slow machine.
const WITHIN: Duration = Duration::from_secs(30);

fn localixd(home: &Home, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_localixd"));
    command
        .args(args)
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "warn")
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    command
}

fn request(id: u64, method: &str, params: &Value) -> String {
    format!(
        "{}\n",
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    )
}

fn initialize(id: u64) -> String {
    let params = json!({ "protocolVersion": 2,
        "capabilities": { "_meta": localixd_contracts::meta::advertisement() },
        "info": { "name": "end-of-input-test", "version": "0" } });
    request(id, "initialize", &params)
}

fn session_new(id: u64, home: &Home) -> String {
    request(
        id,
        "session/new",
        &json!({ "cwd": home.work(), "mcpServers": [] }),
    )
}

/// Everything the process writes until it ends, as messages, and that it ended with 0.
async fn rest_and_exit(child: &mut Child) -> Vec<Value> {
    let mut stdout = child.stdout.take().unwrap();
    let mut text = String::new();
    tokio::time::timeout(WITHIN, stdout.read_to_string(&mut text))
        .await
        .expect("the process ended its output")
        .unwrap();
    let status = tokio::time::timeout(WITHIN, child.wait())
        .await
        .expect("the process ended")
        .unwrap();
    assert!(status.success(), "{status:?}");
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The answer to `id` among `messages`.
fn answer(messages: &[Value], id: u64) -> &Value {
    messages
        .iter()
        .find(|message| message["id"] == id && message.get("method").is_none())
        .unwrap_or_else(|| panic!("no answer to {id} in {messages:#?}"))
}

/// The input carries an `initialize` and a `session/new`, then closes at once: both are answered.
async fn answers_what_it_read(home: &Home, mut child: Child) {
    let mut input = child.stdin.take().unwrap();
    let lines = format!("{}{}", initialize(1), session_new(2, home));
    input.write_all(lines.as_bytes()).await.unwrap();
    drop(input);
    let messages = rest_and_exit(&mut child).await;
    assert_eq!(answer(&messages, 1)["result"]["protocolVersion"], 2);
    let made = answer(&messages, 2);
    assert!(made["result"]["sessionId"].is_string(), "{made}");
}

#[tokio::test]
async fn embedded_answers_what_it_read_before_its_input_closed() {
    let home = Home::new();
    let child = localixd(&home, &["acp", "--embedded"]).spawn().unwrap();
    answers_what_it_read(&home, child).await;
}

/// `acp --embedded` serves when `serve` cannot, and `serve` refuses a broken `daemon.toml`: the
/// embedded daemon says the file in its log, takes the defaults and answers.
#[tokio::test]
async fn embedded_with_a_broken_daemon_toml_warns_and_answers() {
    let home = Home::new();
    let settings = home.path().join("daemon.toml");
    std::fs::write(&settings, "[harnesses]\nidle_minutes = 0\n").unwrap();
    let file = home.path().join("embedded.log");
    let mut child = localixd(&home, &["acp", "--embedded"])
        .env("LOCALIXD_LOG_FILE", &file)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(initialize(1).as_bytes()).await.unwrap();
    drop(input);
    let messages = rest_and_exit(&mut child).await;
    assert_eq!(answer(&messages, 1)["result"]["protocolVersion"], 2);
    let log = std::fs::read_to_string(&file).unwrap();
    let warned = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|line| line["event"] == "daemon_toml.ignored")
        .unwrap_or_else(|| panic!("no warning in {log}"));
    assert_eq!(warned["level"], "warn");
    let named = warned.to_string();
    assert!(
        named.contains("daemon.toml") && named.contains("idle_minutes"),
        "{named}"
    );
}

/// A turn waiting on a question nobody can answer any more, for a client of `version`: the daemon
/// ends, its harness with it, the turn fails (D6) and the process exits; every request was
/// answered, a v1 client's `session/prompt` (answered when its turn ends) with that failure.
async fn fails_a_turn_in_flight(version: u64) -> Vec<Value> {
    let home = Home::new();
    let mut child = localixd(&home, &["acp", "--embedded"]).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut messages = Vec::new();
    let mut next = async |messages: &mut Vec<Value>| {
        let line = tokio::time::timeout(WITHIN, output.next_line()).await;
        let line = line.expect("the daemon wrote or ended").unwrap()?;
        messages.push(serde_json::from_str::<Value>(&line).unwrap());
        messages.last().cloned()
    };
    let params = json!({ "protocolVersion": version, "clientCapabilities": {},
        "capabilities": {}, "info": { "name": "end-of-input-test", "version": "0" } });
    let lines = format!(
        "{}{}",
        request(1, "initialize", &params),
        session_new(2, &home)
    );
    input.write_all(lines.as_bytes()).await.unwrap();
    let session = loop {
        let message = next(&mut messages).await.unwrap();
        if message["id"] == 2 {
            break message["result"]["sessionId"].clone();
        }
    };
    let prompt = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": "permit" }] });
    let line = request(3, "session/prompt", &prompt);
    input.write_all(line.as_bytes()).await.unwrap();
    // The question reaches the client: the turn is in flight.
    while next(&mut messages).await.unwrap()["method"] != "session/request_permission" {}
    drop(input);
    while next(&mut messages).await.is_some() {}
    let status = tokio::time::timeout(WITHIN, child.wait()).await.unwrap();
    assert!(status.unwrap().success());
    answer(&messages, 1);
    answer(&messages, 3);
    messages
}

#[tokio::test]
async fn embedded_ends_a_v2_turn_in_flight_when_its_input_closes() {
    let messages = fails_a_turn_in_flight(2).await;
    assert!(answer(&messages, 3)["result"]["messageId"].is_string());
}

#[tokio::test]
async fn embedded_fails_a_v1_turn_in_flight_when_its_input_closes() {
    let messages = fails_a_turn_in_flight(1).await;
    let failed = answer(&messages, 3);
    assert!(failed["error"]["code"].is_i64(), "{failed}");
}

/// `acp` through a running `serve`: what `serve` answers to the requests carried before the input
/// closed reaches the client before `acp` exits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridged_acp_delivers_what_is_on_its_way_before_it_exits() {
    let home = Home::new();
    let mut serve = localixd(&home, &["serve"])
        .env("LOCALIXD_LOG", "info")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(serve.stderr.take().unwrap()).lines();
    tokio::time::timeout(WITHIN, async {
        while let Some(line) = log.next_line().await.unwrap() {
            if line.contains("\"socket.listening\"") {
                return;
            }
        }
        panic!("serve ended before it listened");
    })
    .await
    .unwrap();
    let bridged = localixd(&home, &["acp"]).spawn().unwrap();
    answers_what_it_read(&home, bridged).await;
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
}

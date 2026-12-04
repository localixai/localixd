//! Usage through the real daemon (`localixd acp --embedded`): a harness whose definition in
//! `harnesses.toml` has `limits` (the test kit's `fake-agent` under a made-up id) says one plan
//! window in the `_meta` of a `session/update`; a watching client is told the window as
//! `_ai.localix/usage/changed`, sees the update without the harness's key (D4), and lists it.
//! A harness without `limits` (`fake`) is `unavailable`, `not-supported`. A harness whose `limits`
//! ask its own program (a shell playing one) is asked when a client watches, the watcher hears its
//! window, and a daemon started again on the same home lists it at once from `daemon.db`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

use std::process::Stdio;
use std::time::Duration;

use localixd_conformance::{Home, fake_agent};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};

/// Far longer than any answer takes: a failure is a missing answer, never a slow machine.
const WITHIN: Duration = Duration::from_secs(20);

/// 2100-01-01T00:00:00Z, in seconds: when the window resets, long after any run.
const RESETS: u64 = 4_102_444_800;

/// The conformance home with a second harness, `metered`, whose word sits at
/// `_meta["vendor.example/limit"]`.
fn home() -> Home {
    let home = Home::new();
    let fake = serde_json::to_string(&fake_agent().display().to_string()).unwrap();
    let metered = format!(
        "\n[[harness]]\nid = \"metered\"\nname = \"Metered\"\nargv = [{fake}]\n\n\
         [harness.limits]\nat = [\"_meta\", \"vendor.example/limit\"]\nwindow = [\"kind\"]\n\
         used = [\"used\"]\nusedOf = 1.0\nresets = [\"resets\"]\nresetsIn = \"seconds\"\n\n\
         [harness.limits.windows.short]\nid = \"five_hour\"\nlabel = \"5-hour\"\n"
    );
    let path = home.path().join("harnesses.toml");
    let mut harnesses = std::fs::read_to_string(&path).unwrap();
    harnesses.push_str(&metered);
    std::fs::write(&path, harnesses).unwrap();
    home
}

struct Client {
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    next: u64,
    notes: Vec<Value>,
}

impl Client {
    async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let request =
            json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        let line = format!("{request}\n");
        self.input.write_all(line.as_bytes()).await.unwrap();
        self.next
    }

    /// The next message `wanted` takes, keeping every notification read on the way.
    async fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = tokio::time::timeout(WITHIN, self.output.next_line()).await;
            let message: Value = serde_json::from_str(&line.unwrap().unwrap().unwrap()).unwrap();
            if wanted(&message) {
                return message;
            }
            if message.get("id").is_none() {
                self.notes.push(message);
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        let answer = self.until(|message| message["id"] == id && message.get("method").is_none());
        answer.await["result"].clone()
    }
}

/// An entry without the moments it was sent at.
fn shape(entry: &Value) -> Value {
    let mut entry = entry.clone();
    let object = entry.as_object_mut().unwrap();
    object.remove("checkedAt").unwrap();
    object.remove("ageMs").unwrap();
    for window in object["windows"].as_array_mut().unwrap() {
        window.as_object_mut().unwrap().remove("seenAt").unwrap();
    }
    entry
}

#[tokio::test]
async fn a_harness_with_limits_tells_its_window_in_meta_and_a_watcher_hears_it() {
    let home = home();
    let (_daemon, mut client) = started(&home).await;
    let listed = client.call("_ai.localix/usage/list", json!({})).await;
    let entries: Vec<Value> = listed["usage"]
        .as_array()
        .unwrap()
        .iter()
        .map(shape)
        .collect();
    assert_eq!(
        entries,
        [
            json!({ "harness": "fake", "state": "unavailable", "reason": "not-supported",
                "windows": [], "stale": false }),
            json!({ "harness": "metered", "state": "ok", "windows": [], "stale": false }),
        ]
    );
    client.call("_ai.localix/usage/watch", json!({})).await;
    let picked = json!({ "ai.localix/harness": { "id": "metered" } });
    let new = json!({ "cwd": home.work(), "mcpServers": [], "_meta": picked });
    let session = client.call("session/new", new).await["sessionId"].clone();
    let text = format!("limit short 0.42 {RESETS}");
    let prompt = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] });
    client.send("session/prompt", prompt).await;
    let changed = client
        .until(|message| message["method"] == "_ai.localix/usage/changed")
        .await;
    let window = json!({ "id": "five_hour", "label": "5-hour", "usedPercent": 42.0,
        "resetsAt": "2100-01-01T00:00:00.000Z" });
    assert_eq!(
        shape(&changed["params"]["usage"][0]),
        json!({ "harness": "metered", "state": "ok", "windows": [window], "stale": false })
    );
    let usage_update = client
        .notes
        .iter()
        .find(|note| note["params"]["update"]["sessionUpdate"] == "usage_update")
        .expect("the client watching the session got its usage update");
    assert!(
        usage_update["params"]["update"]["_meta"]
            .get("vendor.example/limit")
            .is_none(),
        "the harness's key crossed to a client (D4): {usage_update}"
    );
    let listed = client.call("_ai.localix/usage/refresh", json!({})).await;
    assert_eq!(listed["usage"][1]["windows"][0]["usedPercent"], json!(42.0));
}

/// A harness `asked` whose `limits` ask its own program, here a shell that answers like one: the
/// 5-hour window at 33 %.
fn asked_home() -> Home {
    let home = Home::new();
    let fake = serde_json::to_string(&fake_agent().display().to_string()).unwrap();
    let script = r#"read a; echo "{\"method\":\"hello\"}"; echo "{\"id\":1,\"result\":{}}"; read b; read c; echo "{\"id\":3,\"result\":{\"limits\":{\"primary\":{\"usedPercent\":33,\"resetsAt\":4102444800},\"credits\":{}}}}""#;
    let asked = format!(
        "\n[[harness]]\nid = \"asked\"\nname = \"Asked\"\nargv = [{fake}]\n\n\
         [harness.limits]\nat = [\"result\"]\neach = [\"limits\"]\nused = [\"usedPercent\"]\n\
         usedOf = 100\nresets = [\"resetsAt\"]\n\
         windows = {{ primary = {{ id = \"five_hour\", label = \"5-hour\" }} }}\n\n\
         [harness.limits.ask]\ncommand = [\"/bin/sh\", \"-c\", '{script}']\ncalls = [\n  \
         {{ method = \"initialize\", params = {{ clientInfo = {{ name = \"localixd\" }} }} }},\n  \
         {{ method = \"initialized\", notification = true }},\n  {{ method = \"limits/read\" }},\n]\n"
    );
    let path = home.path().join("harnesses.toml");
    let mut harnesses = std::fs::read_to_string(&path).unwrap();
    harnesses.push_str(&asked);
    std::fs::write(&path, harnesses).unwrap();
    home
}

/// A daemon over `home` (`acp --embedded`) and its client, initialized.
async fn started(home: &Home) -> (tokio::process::Child, Client) {
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_localixd"))
        .args(["acp", "--embedded"])
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut client = Client {
        input: daemon.stdin.take().unwrap(),
        output: BufReader::new(daemon.stdout.take().unwrap()).lines(),
        next: 0,
        notes: Vec::new(),
    };
    let info = json!({ "name": "usage-test", "version": "0" });
    let capabilities = json!({ "_meta": localixd_contracts::meta::advertisement() });
    let hello = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": info });
    client.call("initialize", hello).await;
    (daemon, client)
}

#[tokio::test]
async fn a_harness_program_is_asked_on_watch_and_its_windows_outlive_a_restart() {
    let home = asked_home();
    let (mut daemon, mut client) = started(&home).await;
    let watched = client.call("_ai.localix/usage/watch", json!({})).await;
    assert_eq!(watched, json!({}), "answered at once, before the program");
    let changed = client
        .until(|message| message["method"] == "_ai.localix/usage/changed")
        .await;
    let window = json!({ "id": "five_hour", "label": "5-hour", "usedPercent": 33.0,
        "resetsAt": "2100-01-01T00:00:00.000Z" });
    assert_eq!(
        shape(&changed["params"]["usage"][0]),
        json!({ "harness": "asked", "state": "ok", "windows": [window], "stale": false })
    );
    drop(client);
    daemon.wait().await.unwrap();
    let (_daemon, mut client) = started(&home).await;
    let listed = client.call("_ai.localix/usage/list", json!({})).await;
    let asked = listed["usage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["harness"] == "asked")
        .unwrap()
        .clone();
    assert_eq!(
        asked["windows"][0]["usedPercent"],
        json!(33.0),
        "kept: {asked}"
    );
    assert!(asked["ageMs"].as_u64().is_some());
}

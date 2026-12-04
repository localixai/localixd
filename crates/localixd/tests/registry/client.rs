//! A client changes the harnesses through the real daemon (`localixd acp --embedded`): the
//! registry's agents listed, one added with its step told as `_ai.localix/harnesses/preparing`
//! and the list after it, then taken away; what `localixd harness` does, asked over ACP.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use super::add::registry;

/// Far longer than an answer takes: a failure is a missing answer, never a slow machine.
const WITHIN: Duration = Duration::from_secs(60);

pub(super) struct Client {
    _daemon: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    next: u64,
    notes: Vec<Value>,
}

impl Client {
    pub(super) async fn start(
        home: &Path,
        env: &std::collections::BTreeMap<String, String>,
    ) -> Self {
        let mut daemon = Command::new(env!("CARGO_BIN_EXE_localixd"));
        daemon
            .args(["acp", "--embedded"])
            .env("LOCALIXD_HOME", home)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut daemon = daemon.spawn().unwrap();
        let mut client = Self {
            input: daemon.stdin.take().unwrap(),
            output: BufReader::new(daemon.stdout.take().unwrap()).lines(),
            _daemon: daemon,
            next: 0,
            notes: Vec::new(),
        };
        let meta = localixd_contracts::meta::advertisement();
        let info = json!({ "name": "manage-test", "version": "0" });
        let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": meta }, "info": info });
        client.call("initialize", init).await;
        client
    }

    /// `method`'s answer, whole: its `result` or its `error`.
    pub(super) async fn call(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let line = format!("{request}\n");
        self.input.write_all(line.as_bytes()).await.unwrap();
        loop {
            let line = tokio::time::timeout(WITHIN, self.output.next_line()).await;
            let message: Value = serde_json::from_str(&line.unwrap().unwrap().unwrap()).unwrap();
            if message["id"] == id && message.get("method").is_none() {
                return message;
            }
            if message.get("id").is_none() {
                self.notes.push(message);
            }
        }
    }

    /// The agent `id` among the registry's, as the daemon lists them now.
    async fn agent(&mut self, id: &str) -> Value {
        let listed = self
            .call("_ai.localix/harnesses/available", json!({}))
            .await;
        let agents = listed["result"]["agents"].as_array().unwrap().clone();
        agents.into_iter().find(|agent| agent["id"] == id).unwrap()
    }

    /// The states the add's step went through, in order, and whether the last report ended.
    fn install_states(&self, id: &str) -> (Vec<String>, bool) {
        let reports: Vec<&Value> = (self.notes.iter())
            .filter(|note| note["method"] == "_ai.localix/harnesses/preparing")
            .map(|note| &note["params"])
            .collect();
        let mut states: Vec<String> = (reports.iter())
            .flat_map(|report| report["steps"].as_array().unwrap().clone())
            .filter(|step| step["kind"] == "install" && step["harness"] == id)
            .map(|step| step["state"].as_str().unwrap().to_owned())
            .collect();
        states.dedup();
        let ended = reports.last().is_some_and(|report| report["done"] == true);
        (states, ended)
    }
}

pub(super) fn ids(harnesses: &Value) -> Vec<String> {
    (harnesses.as_array().unwrap().iter())
        .map(|harness| harness["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_lists_adds_and_removes_an_agent_of_the_registry() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let env = registry(folder.path(), "http://i.example/a.svg").await;
    let mut client = Client::start(&home, &env).await;

    let before = client.agent("example-agent").await;
    assert_eq!(before["added"], false, "{before}");
    assert_eq!(before["name"], "Example Agent");
    assert_eq!(before["description"], "An agent for the tests");
    assert_eq!(
        before["install"],
        "npm package, SHA-512 checked, run with node"
    );

    let added = client
        .call(
            "_ai.localix/harnesses/add",
            json!({ "id": "example-agent" }),
        )
        .await;
    let result = &added["result"];
    assert!(
        ids(&result["harnesses"]).contains(&"example-agent".to_owned()),
        "{added}"
    );
    assert_eq!(result["changed"], json!(["example-agent"]), "{added}");
    assert_eq!(
        result["notes"],
        json!(["its icon is not on https, so not kept"]),
        "{added}"
    );
    let (states, ended) = client.install_states("example-agent");
    assert_eq!(states, ["running", "done"]);
    assert!(ended, "the last report did not end");
    assert!(
        (client.notes.iter()).any(|note| note["method"] == "_ai.localix/harnesses/changed"),
        "no client heard of it: {:?}",
        client.notes
    );
    assert_eq!(client.agent("example-agent").await["added"], true);

    let again = client
        .call(
            "_ai.localix/harnesses/add",
            json!({ "id": "example-agent" }),
        )
        .await;
    assert_eq!(again["error"]["code"], -32602, "{again}");

    let removed = client
        .call(
            "_ai.localix/harnesses/remove",
            json!({ "id": "example-agent" }),
        )
        .await;
    assert!(
        !ids(&removed["result"]["harnesses"]).contains(&"example-agent".to_owned()),
        "{removed}"
    );
    assert_eq!(client.agent("example-agent").await["added"], false);
}

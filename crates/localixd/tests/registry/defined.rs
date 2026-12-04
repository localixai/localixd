//! A client adds an ACP agent the registry does not list, by its command, through the real daemon
//! (`localixd acp --embedded`): it is written into `harnesses.toml` with the person's comments
//! kept, listed with its state and as removable, and taken out again; what is not the client's
//! to add or remove is refused (`-32602`).

use serde_json::{Value, json};

use super::add::registry;
use super::client::{Client, ids};

const PERSON: &str = r#"# My own agents.
[[harness]]
id = "mine"   # the one I use
name = "Mine"
argv = ["/bin/sh"]

# Mine, faster.
[[harness]]
id = "mine-fast"
extends = "mine"
argv = ["/bin/sh", "-f"]
"#;

fn harness<'a>(result: &'a Value, id: &str) -> &'a Value {
    let harnesses = result["harnesses"].as_array().unwrap();
    harnesses
        .iter()
        .find(|harness| harness["id"] == id)
        .unwrap()
}

fn refused(answer: &Value, says: &str) {
    assert_eq!(answer["error"]["code"], -32602, "{answer}");
    assert!(
        answer["error"].to_string().contains(says),
        "{says}: {answer}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_adds_an_agent_by_its_command_and_removes_it() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let file = home.join("harnesses.toml");
    std::fs::write(&file, PERSON).unwrap();
    let env = registry(folder.path(), "http://i.example/a.svg").await;
    let mut client = Client::start(&home, &env).await;

    let command =
        json!({ "name": "Other", "argv": ["other-agent", "--acp"], "env": { "MODE": "acp" } });
    let add = json!({ "id": "other", "command": command });
    let added = client.call("_ai.localix/harnesses/add", add.clone()).await;
    let result = &added["result"];
    let other = harness(result, "other");
    assert_eq!(other["name"], "Other", "{added}");
    assert_eq!(other["source"], "config");
    assert_eq!(other["state"], "missing", "not on PATH: {other}");
    assert_eq!(other["command"], "other-agent");
    assert_eq!(other["removable"], true);
    assert_eq!(harness(result, "mine")["removable"], true);
    assert!(
        harness(result, "mine-fast").get("removable").is_none(),
        "{added}"
    );
    assert_eq!(result["changed"], json!(["other"]), "{added}");
    let notes = result["notes"].to_string();
    assert!(notes.contains("other-agent is not found"), "{notes}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(PERSON), "the person's text kept:\n{text}");
    assert!(text.contains("id = \"other\""), "{text}");

    refused(
        &client.call("_ai.localix/harnesses/add", add).await,
        "other",
    );
    let fast = json!({ "id": "mine-fast", "force": true, "command": command });
    refused(
        &client.call("_ai.localix/harnesses/add", fast).await,
        "extends",
    );
    let relative = json!({ "id": "rel", "command": { "name": "Rel", "argv": ["bin/rel"] } });
    refused(
        &client.call("_ai.localix/harnesses/add", relative).await,
        "relative",
    );
    let gone = json!({ "id": "mine-fast" });
    refused(
        &client.call("_ai.localix/harnesses/remove", gone).await,
        "extends",
    );

    let removed = client
        .call("_ai.localix/harnesses/remove", json!({ "id": "other" }))
        .await;
    assert!(
        !ids(&removed["result"]["harnesses"]).contains(&"other".to_owned()),
        "{removed}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), PERSON);
}

/// `localixd harness remove` takes an agent a client added by its command out of `harnesses.toml`
/// as `harnesses/remove` does (one path, `defined::remove`), and says what it cannot take.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_removes_an_agent_added_by_its_command() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let file = home.join("harnesses.toml");
    std::fs::write(&file, PERSON).unwrap();
    let env = registry(folder.path(), "http://i.example/a.svg").await;
    let mut client = Client::start(&home, &env).await;
    let command = json!({ "name": "Other", "argv": ["other-agent", "--acp"] });
    let add = json!({ "id": "other", "command": command });
    client.call("_ai.localix/harnesses/add", add).await;
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("id = \"other\"")
    );

    let run = |id: &str| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_localixd"))
            .args(["harness", "remove", id])
            .env("LOCALIXD_HOME", &home)
            .envs(&env)
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (ok, said, error) = run("other");
    assert!(ok, "stdout {said} stderr {error}");
    assert!(said.contains("removed other"), "{said}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), PERSON);
    drop(client);
    let mut fresh = Client::start(&home, &env).await;
    let listed = fresh.call("_ai.localix/harnesses/list", json!({})).await;
    assert!(
        !ids(&listed["result"]["harnesses"]).contains(&"other".to_owned()),
        "{listed}"
    );

    let (ok, _said, error) = run("mine-fast");
    assert!(!ok && error.contains("extends"), "{error}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), PERSON);
}

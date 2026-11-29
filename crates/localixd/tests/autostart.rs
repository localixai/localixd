//! `localixd acp` and the one shared `serve` of a folder, as editors run them (V3's way: the real
//! program, the test kit's fake agent as the harness): a cold `acp` starts a detached `serve` and
//! is answered through it; two at once start one; a `serve` started by hand while one runs says
//! so and exits 0; a client leaving mid-turn leaves the turn running in the `serve` (D6); a
//! replaced program retires the `serve` only once its turn ended, and every bridging `acp` then
//! exits 0, as it does after `localixd stop`; a `serve` killed ends them with a failure. Each case
//! stops what it started ([`Stopper`]).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "autostart/fixture.rs"]
mod fixture;

use fixture::{Client, Stopper, daemon_log, localixd, localixd_at, serve_pid};
use localixd_conformance::Home;
use serde_json::json;

/// A session on the fake, from a client that has said `initialize`.
async fn session(client: &mut Client, home: &Home) -> serde_json::Value {
    let new = json!({ "cwd": home.work(), "mcpServers": [] });
    client.call("session/new", new).await["sessionId"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cold_acp_starts_a_serve_that_outlives_it_and_stop_ends_its_bridges_with_0() {
    let home = Home::new();
    let _serve = Stopper(&home);
    let mut first = Client::start(localixd(&home, &["acp"]), &home, "acp-1");
    let initialized = first.initialize().await;
    assert_eq!(
        initialized["_meta"]["ai.localix/daemon"]["harnesses"][0]["id"],
        "fake"
    );
    let pid = serve_pid(&home).expect("serve wrote its pid");
    assert_ne!(Some(pid), first.child.id(), "a process of its own");
    let mode = std::fs::metadata(home.path().join("daemon.log"))
        .map(|found| std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o777);
    assert_eq!(mode.unwrap(), 0o600, "its log is the owner's alone (S4)");
    assert!(first.leave().await.success());
    assert!(
        home.path().join("daemon.sock").exists(),
        "serve outlives acp"
    );

    // The next `acp` bridges to it; `localixd stop` ends it, and the bridge exits 0.
    let mut second = Client::start(localixd(&home, &["acp"]), &home, "acp-2");
    second.initialize().await;
    let stopped = localixd(&home, &["stop"]).output().await.unwrap();
    let said = String::from_utf8_lossy(&stopped.stdout);
    assert!(stopped.status.success(), "{stopped:?}");
    assert_eq!(said, format!("localixd stopped (pid {pid})\n"));
    assert!(second.wait().await.success(), "{}", second.logged());
    assert!(!home.path().join("daemon.sock").exists());
    let again = localixd(&home, &["stop"]).output().await.unwrap();
    assert!(again.status.success());
    assert_eq!(again.stdout, b"localixd is not running\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_cold_acp_at_once_share_one_serve() {
    let home = Home::new();
    let _serve = Stopper(&home);
    let mut one = Client::start(localixd(&home, &["acp"]), &home, "acp-1");
    let mut two = Client::start(localixd(&home, &["acp"]), &home, "acp-2");
    let (first, second) = tokio::join!(one.initialize(), two.initialize());
    for initialized in [first, second] {
        assert_eq!(initialized["protocolVersion"], 2, "{initialized}");
    }
    for client in [&one, &two] {
        assert!(
            !client.logged().contains("serve.not_started"),
            "{}",
            client.logged()
        );
    }
    let log = daemon_log(&home);
    assert_eq!(log.matches("\"socket.listening\"").count(), 1, "{log}");
    let access = std::fs::read_to_string(home.path().join("access.log")).unwrap();
    let through = r#""event":"connect","device":"local","via":"socket"}"#;
    assert_eq!(access.matches(through).count(), 2, "{access}");
    assert!(one.leave().await.success());
    assert!(two.leave().await.success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_serve_started_while_one_runs_says_so_and_exits_0() {
    let home = Home::new();
    let _serve = Stopper(&home);
    let mut client = Client::start(localixd(&home, &["acp"]), &home, "acp");
    client.initialize().await;
    let pid = serve_pid(&home).unwrap();
    let again = localixd(&home, &["serve"]).output().await.unwrap();
    assert!(again.status.success(), "{again:?}");
    let socket = home.path().join("daemon.sock");
    let said = format!(
        "localixd: already running on {} (pid {pid})\n",
        socket.display()
    );
    assert_eq!(String::from_utf8_lossy(&again.stdout), said);
    assert_eq!(
        serve_pid(&home),
        Some(pid),
        "the running one keeps the folder"
    );
    assert!(client.leave().await.success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_leaving_mid_turn_leaves_the_turn_running_in_serve() {
    let home = Home::new();
    let _serve = Stopper(&home);
    let mut first = Client::start(localixd(&home, &["acp"]), &home, "acp-1");
    first.initialize().await;
    let id = session(&mut first, &home).await;
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "slow 20 100" }] });
    first.call("session/prompt", prompt).await;
    first
        .until(|message| message["params"]["update"]["content"]["text"] == "0 ")
        .await;
    assert!(first.leave().await.success());

    let mut second = Client::start(localixd(&home, &["acp"]), &home, "acp-2");
    second.initialize().await;
    let resume = json!({ "sessionId": id, "cwd": home.work(), "mcpServers": [] });
    second.call("session/resume", resume).await;
    second.idle().await;
    assert!(
        second.said("19 "),
        "the turn ran to its end: {:?}",
        second.notes
    );
    assert!(second.leave().await.success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replaced_program_retires_serve_after_its_turn_and_the_bridge_exits_0() {
    let home = Home::new();
    let _serve = Stopper(&home);
    // The program run from a copy the case may replace, as an install or npm replaces it.
    let program = home.bin().join("localixd");
    std::fs::copy(env!("CARGO_BIN_EXE_localixd"), &program).unwrap();
    let mut client = Client::start(localixd_at(&program, &home, &["acp"]), &home, "acp");
    client.initialize().await;
    let id = session(&mut client, &home).await;
    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "slow 30 100" }] });
    client.call("session/prompt", prompt).await;
    client
        .until(|message| message["params"]["update"]["content"]["text"] == "0 ")
        .await;
    let next = home.bin().join(".localixd.next");
    std::fs::copy(env!("CARGO_BIN_EXE_localixd"), &next).unwrap();
    std::fs::rename(&next, &program).unwrap();

    client.idle().await;
    assert!(
        client.said("29 "),
        "the turn ran to its end: {:?}",
        client.notes
    );
    let ended = client.wait().await;
    assert!(ended.success(), "{ended:?}: {}", client.logged());
    let log = daemon_log(&home);
    assert!(
        log.contains(r#""event":"daemon.retiring","turning":"true""#),
        "retired mid-turn: {log}"
    );
    assert!(!home.path().join("daemon.sock").exists(), "{log}");

    // The client starts `acp` again at once, as a 0 exit tells it: a new `serve` answers.
    let retired = serve_pid(&home);
    let mut next = Client::start(localixd_at(&program, &home, &["acp"]), &home, "acp-next");
    next.initialize().await;
    assert_ne!(serve_pid(&home), retired, "a new serve holds the folder");
    assert!(next.leave().await.success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_serve_killed_ends_its_bridges_with_a_failure() {
    let home = Home::new();
    let _serve = Stopper(&home);
    let mut client = Client::start(localixd(&home, &["acp"]), &home, "acp");
    client.initialize().await;
    let pid = serve_pid(&home).unwrap().to_string();
    let killed = tokio::process::Command::new("kill")
        .args(["-9", &pid])
        .status()
        .await
        .unwrap();
    assert!(killed.success());
    let ended = client.wait().await;
    assert!(!ended.success(), "a crash is not a hand-over: {ended:?}");
}

/// A client that leaves by closing its input closes its bridge's connection with a WebSocket close,
/// so the `serve` reads a normal close, not a failed connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_leaving_closes_its_bridge_cleanly() {
    let home = Home::new();
    let _serve = Stopper(&home);
    for name in ["acp-1", "acp-2"] {
        let mut client = Client::start(localixd(&home, &["acp"]), &home, name);
        client.initialize().await;
        assert!(client.leave().await.success());
    }
    // Stopped and waited for: everything it logged of those connections is written.
    let stopped = localixd(&home, &["stop"]).output().await.unwrap();
    assert!(stopped.status.success(), "{stopped:?}");
    let log = daemon_log(&home);
    assert!(!log.contains("client.connection_failed"), "{log}");
}

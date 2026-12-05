//! `serve`'s flags (LXD-031): `--listen`, `--allow` and `--insecure` set the TCP port over
//! `daemon.toml`, and the start's log says where each came from; this machine connects to a port
//! other machines reach, as the allow list always lets it in; and protected mode refuses such a
//! port at start, before the socket is claimed, unless both an allow list and `--insecure` are
//! given, saying what to add.

use std::process::Output;

use crate::support::{WITHIN, daemon, free_port, open, stop, tcp};
use localixd_conformance::Home;
use tokio::net::UnixStream;
use tokio::process::Child;

/// `serve` with `args` on `home`, its log at `info`, once its socket answers.
async fn serve_with(home: &Home, args: &[&str]) -> Child {
    let mut command = daemon(home, &[&["serve"], args].concat());
    let child = command.env("LOCALIXD_LOG", "info").spawn().unwrap();
    let socket = home.path().join("daemon.sock");
    tokio::time::timeout(WITHIN, async {
        while UnixStream::connect(&socket).await.is_err() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    child
}

/// The owner's token opens ACP on `port` from this machine.
async fn owner_connects(home: &Home, port: u16) {
    let token = std::fs::read_to_string(home.path().join("token")).unwrap();
    let auth = format!("Bearer {}", token.trim());
    let url = format!("ws://127.0.0.1:{port}/acp");
    drop(open(tcp(port).await, &url, &[("authorization", &auth)]).await);
}

/// The daemon log's line for `event`.
fn logged(home: &Home, event: &str) -> String {
    let log = std::fs::read_to_string(home.path().join("daemon.log")).unwrap_or_default();
    let needle = format!("\"{event}\"");
    log.lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("no {event} in {log}"))
        .to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_flags_set_the_port_over_daemon_toml_and_this_machine_connects() {
    let home = Home::new();
    let (port, other) = (free_port(), free_port());
    home.settings(&format!("[listen]\ntcp = \"127.0.0.1:{other}\"\n"))
        .unwrap();
    let listen = format!("127.0.0.1:{port}");
    let serve = serve_with(&home, &["--listen", &listen, "--allow", "10.0.0.5"]).await;
    owner_connects(&home, port).await;
    stop(serve).await;
    let said = logged(&home, "tcp.listening");
    for field in [
        "\"from\":\"flag\"",
        "\"allow_from\":\"flag\"",
        "\"insecure\":\"false\"",
        "\"insecure_from\":\"default\"",
    ] {
        assert!(said.contains(field), "{field}: {said}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_other_machines_reach_lets_this_machine_in_with_an_allow_list_and_insecure() {
    let home = Home::new();
    let port = free_port();
    home.settings("[listen]\nallow = [\"10.9.9.9\"]\n").unwrap();
    let listen = format!("0.0.0.0:{port}");
    let serve = serve_with(&home, &["--listen", &listen, "--insecure"]).await;
    owner_connects(&home, port).await;
    stop(serve).await;
    let said = logged(&home, "tcp.listening");
    assert!(
        said.contains("\"allow\":\"this machine,10.9.9.9\""),
        "{said}"
    );
    assert!(said.contains("\"allow_from\":\"daemon.toml\""), "{said}");
    assert!(logged(&home, "tcp.insecure").contains("plain ws://"));
}

async fn refused(home: &Home, args: &[&str]) -> String {
    let output: Output =
        tokio::time::timeout(WITHIN, daemon(home, &[&["serve"], args].concat()).output())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!home.path().join("daemon.sock").exists());
    String::from_utf8(output.stderr).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protected_mode_refuses_a_network_port_without_an_allow_list_and_insecure() {
    let home = Home::new();
    let listen = format!("0.0.0.0:{}", free_port());
    let neither = refused(&home, &["--listen", &listen]).await;
    assert!(
        neither.starts_with(&format!("localixd: {listen} (--listen) is reached")),
        "{neither}"
    );
    assert!(neither.contains("add --allow <ip|cidr,...>"), "{neither}");
    assert!(
        neither.contains("and --insecure (or [listen] insecure = true)"),
        "{neither}"
    );
    let no_insecure = refused(&home, &["--listen", &listen, "--allow", "10.0.0.0/8"]).await;
    assert!(no_insecure.contains("add --insecure"), "{no_insecure}");
    home.settings(&format!("[listen]\ntcp = \"{listen}\"\ninsecure = true\n"))
        .unwrap();
    let no_allow = refused(&home, &[]).await;
    assert!(
        no_allow.contains("([listen] tcp in daemon.toml)"),
        "{no_allow}"
    );
    assert!(
        no_allow.contains("add --allow") && !no_allow.contains("add --insecure"),
        "{no_allow}"
    );
}

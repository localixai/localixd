//! `serve`'s listeners (V3, outcomes against their recordings in `listen/traces/`, recorded from
//! the Bun daemon): the TCP port `daemon.toml` sets, where a program's token from `devices add
//! --token` connects and a wrong one is turned away with the recorded status and words, a
//! browser's ticket is good once, and a revoke closes the device's connections `4403`; the
//! socket's `local` revoked by `access.toml`, closed and then refused; `devices add` handing a
//! browser's invite to the running `serve`; and what `access.log` says of each. `network`: `serve`'s
//! flags and protected mode.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "listen/network.rs"]
mod network;
#[path = "listen/owner.rs"]
mod owner;
#[path = "listen/support.rs"]
mod support;

use localixd_conformance::Home;
use support::{
    access_log, cli, closed, free_port, get, open, plain, recorded, serve, stop, upgrade_headers,
};
use tokio::net::UnixStream;

/// What one daemon did over its TCP port, in order.
async fn tcp_run() -> Vec<String> {
    let home = Home::new();
    let port = free_port();
    home.settings(&format!("[listen]\ntcp = \"127.0.0.1:{port}\"\n"))
        .unwrap();
    let added = cli(&home, &["devices", "add", "ci", "--token"]).await;
    let token = added.lines().nth(1).unwrap().to_owned();
    let serve = serve(&home).await;
    let at = format!("127.0.0.1:{port}");
    let tcp = || support::tcp(port);
    let bearer = format!("authorization: Bearer {token}\r\n");
    let wrong = format!("authorization: Bearer lxd_wrong\r\n{}", upgrade_headers());
    let foreign = format!(
        "origin: https://evil.example\r\n{bearer}{}",
        upgrade_headers()
    );
    let ticket_post = |headers: &str| {
        format!(
            "POST /ticket HTTP/1.1\r\nhost: localhost\r\n{headers}content-length: 0\r\n\
             connection: close\r\n\r\n"
        )
    };
    let mut seen = vec![
        plain(tcp().await, &get("/nope", "")).await,
        plain(tcp().await, &get("/acp", upgrade_headers())).await,
        plain(tcp().await, &get("/acp", &wrong)).await,
        plain(tcp().await, &get("/acp", &foreign)).await,
        plain(tcp().await, &get("/acp", &bearer)).await,
        plain(tcp().await, &get("/ticket", &bearer)).await,
        plain(tcp().await, &ticket_post("")).await,
    ];
    let issued = plain(tcp().await, &ticket_post(&bearer)).await;
    let body: serde_json::Value = serde_json::from_str(issued.split_once(' ').unwrap().1).unwrap();
    seen.push(format!("ticket expires_in {}", body["expires_in"]));
    let ticket = body["ticket"].as_str().unwrap().to_owned();
    let by_ticket = open(tcp().await, &format!("ws://{at}/acp?ticket={ticket}"), &[]).await;
    seen.push(
        plain(
            tcp().await,
            &get(&format!("/acp?ticket={ticket}"), upgrade_headers()),
        )
        .await,
    );
    let auth = format!("Bearer {token}");
    let by_token = open(
        tcp().await,
        &format!("ws://{at}/acp"),
        &[("authorization", &auth)],
    )
    .await;
    cli(&home, &["devices", "revoke", "ci"]).await;
    seen.push(closed(by_token).await);
    seen.push(closed(by_ticket).await);
    seen.extend(access_log(home.path(), 8).await);
    stop(serve).await;
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_connects_on_the_tcp_port_and_a_wrong_one_is_turned_away() {
    let rust = tcp_run().await;
    recorded("tcp", &rust);
    assert_eq!(rust[0], "404 not found");
    assert_eq!(rust[1], "401 a bearer token is needed");
    assert_eq!(rust[2], "401 unknown token");
    assert_eq!(rust[3], "403 this origin may not connect");
    assert_eq!(rust[4], "426 a WebSocket upgrade is needed");
    assert_eq!(rust[8], "401 unknown, used or expired ticket");
    assert_eq!(rust[9], "4403 this device was revoked");
    assert!(
        rust.contains(&r#":"connect","device":"ci","via":"tcp"}"#.to_owned()),
        "{rust:?}"
    );
    assert!(
        rust.contains(&r#":"revoked","device":"ci","reason":"2 connection(s) closed"}"#.to_owned()),
        "{rust:?}"
    );
}

/// What one daemon did when `local` lost its access while connected on the socket, and when
/// `devices add` handed a browser's invite to it.
async fn socket_run() -> Vec<String> {
    let home = Home::new();
    let serve = serve(&home).await;
    let invited = cli(&home, &["devices", "add", "phone", "--profile", "viewer"]).await;
    let mut seen: Vec<String> = invited
        .lines()
        .map(|line| {
            let line = line.split(": ").next().unwrap_or(line);
            line.split(" until ").next().unwrap_or(line).to_owned()
        })
        .collect();
    let path = home.path().join("daemon.sock");
    let connected = open(
        UnixStream::connect(&path).await.unwrap(),
        "ws://localhost/acp",
        &[],
    )
    .await;
    std::fs::write(
        home.path().join("access.toml"),
        "[devices.local]\nprofile = \"chat\"\nexpires = \"2000-01-01\"\n",
    )
    .unwrap();
    seen.push(closed(connected).await);
    seen.push(
        plain(
            UnixStream::connect(&path).await.unwrap(),
            &get("/acp", upgrade_headers()),
        )
        .await,
    );
    seen.extend(access_log(home.path(), 4).await);
    stop(serve).await;
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_revoked_on_the_socket_is_closed_then_refused() {
    let rust = socket_run().await;
    recorded("socket", &rust);
    assert_eq!(rust[0], "in the service, add this browser and type");
    assert_eq!(rust[1], "good");
    assert_eq!(rust[2], "4403 this device was revoked");
    assert_eq!(rust[3], "403 this device may not connect");
    // The command line's own connection first, then the test's.
    assert_eq!(rust[4], r#":"connect","device":"local","via":"socket"}"#);
    assert_eq!(rust[5], rust[4]);
    assert_eq!(
        rust[6],
        r#":"revoked","device":"local","reason":"1 connection(s) closed"}"#
    );
    assert_eq!(
        rust[7],
        r#":"refused","via":"socket","status":403,"reason":"this device may not connect"}"#
    );
}

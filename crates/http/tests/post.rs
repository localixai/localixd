//! `Client::post_json` against a plain-HTTP server on this machine (`POST
//! <service>/daemon/pair`): the JSON body and its headers arrive, any status is answered with its
//! body, a redirect is answered as its status and never followed, the body is cut at its cap, and
//! an address that may not be fetched is refused before anything is sent.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

use std::time::Duration;

use localixd_http::{Client, HttpError};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// What the server heard of one request: its head (lowercased) and its body.
struct Heard {
    head: String,
    body: Vec<u8>,
}

/// A server that answers every request with `status`, `headers` and `body`, and tells each
/// request it heard.
async fn serve(
    status: u16,
    headers: &'static str,
    body: &'static [u8],
) -> (String, mpsc::Receiver<Heard>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (told, heard) = mpsc::channel(8);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let told = told.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                let end = loop {
                    if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                    let read = socket.read(&mut buffer).await.unwrap();
                    assert_ne!(read, 0, "the request ended inside its head");
                    request.extend_from_slice(&buffer[..read]);
                };
                let said = String::from_utf8_lossy(&request[..end]).to_lowercase();
                let length: usize = said
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |value| value.trim().parse().unwrap());
                while request.len() < end + length {
                    let read = socket.read(&mut buffer).await.unwrap();
                    request.extend_from_slice(&buffer[..read]);
                }
                let sent = request[end..end + length].to_vec();
                told.send(Heard {
                    head: said,
                    body: sent,
                })
                .await
                .unwrap();
                let answer = format!(
                    "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n{headers}\r\n",
                    body.len()
                );
                socket.write_all(answer.as_bytes()).await.unwrap();
                socket.write_all(body).await.unwrap();
                let _shut = socket.shutdown().await;
            });
        }
    });
    (base, heard)
}

fn client() -> Client {
    Client::new(Duration::from_secs(10))
}

#[tokio::test(flavor = "multi_thread")]
async fn posts_json_with_its_headers_and_answers_any_status_with_its_body() {
    let (base, mut heard) = serve(200, "content-type: application/json\r\n", br#"{"ok":1}"#).await;
    let sent = br#"{"code":"ABCD-EFGH"}"#;
    let answer = client()
        .post_json(&format!("{base}/daemon/pair"), sent, 1024)
        .await
        .unwrap();
    assert_eq!(answer, (200, br#"{"ok":1}"#.to_vec()));
    let request = heard.recv().await.unwrap();
    assert!(
        request.head.starts_with("post /daemon/pair "),
        "{}",
        request.head
    );
    assert!(request.head.contains("content-type: application/json\r\n"));
    assert!(request.head.contains("accept: application/json\r\n"));
    assert_eq!(request.body, sent);

    let (base, _heard) = serve(410, "", br#"{"error":"gone"}"#).await;
    let gone = client().post_json(&base, b"{}", 1024).await.unwrap();
    assert_eq!(gone, (410, br#"{"error":"gone"}"#.to_vec()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_is_answered_as_its_status_and_never_followed() {
    let (base, mut heard) = serve(307, "location: /elsewhere\r\n", b"").await;
    let answer = client()
        .post_json(&format!("{base}/daemon/pair"), b"{}", 64)
        .await;
    assert_eq!(answer.unwrap(), (307, Vec::new()));
    assert!(
        heard
            .recv()
            .await
            .unwrap()
            .head
            .starts_with("post /daemon/pair ")
    );
    assert!(heard.try_recv().is_err(), "the redirect was not followed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_past_its_cap_or_an_address_not_to_fetch_is_refused() {
    let (base, _heard) = serve(200, "", br#"{"a long answer":"0123456789"}"#).await;
    let over = client().post_json(&base, b"{}", 8).await.unwrap_err();
    assert!(over.to_string().contains("is larger than"), "{over}");
    let plain = client()
        .post_json("http://example.com/daemon/pair", b"{}", 64)
        .await
        .unwrap_err();
    assert_eq!(
        plain,
        HttpError::NotFetchable("http://example.com/daemon/pair".to_owned())
    );
}

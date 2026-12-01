//! What the listener tests share: the daemon started on a home, plain requests, sockets opened
//! with headers of their own, `access.log` read without its moments, and a run held to its
//! recording.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_conformance::{Failure, Home, golden};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpStream, UnixStream};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

/// Far longer than any answer takes: a failure is a missing answer, never a slow machine.
pub(crate) const WITHIN: Duration = Duration::from_secs(30);

pub(crate) fn daemon(home: &Home, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_localixd"));
    command
        .args(args)
        .env("LOCALIXD_HOME", home.path())
        .env("LOCALIXD_LOG", "warn")
        .env("LOCALIXD_LOG_FILE", home.path().join("daemon.log"))
        .env("LOCALIXD_REGISTRY_URL", "file:///nonexistent/registry.json")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

/// The command line run to its end, with what it printed.
pub(crate) async fn cli(home: &Home, args: &[&str]) -> String {
    let output = daemon(home, args).output().await.unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Holds what a run saw, in order, to `listen/traces/<case>.jsonl` (one JSON string a line);
/// `LOCALIXD_CONFORMANCE_RECORD=1` rewrites it, for an intended change of the contract only.
pub(crate) fn recorded(case: &str, seen: &[String]) {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/listen"));
    let mut lines = String::new();
    for one in seen {
        lines.push_str(&serde_json::Value::from(one.as_str()).to_string());
        lines.push('\n');
    }
    if let Err(Failure(why)) = golden::check(root, case, &lines) {
        panic!("{why}");
    }
}

/// A free port on this machine, for `daemon.toml`. The daemon binds it only later, so a port the
/// system hands out (`:0`) and lets go may be handed to the next test running beside this one
/// meanwhile. Ports are given in turn instead, each once per test process, from a span below
/// the systems' own ephemeral ranges (32768 up on Linux, 49152 up on macOS), that process's
/// span starting from its pid; one found taken is skipped.
pub(crate) fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    const FIRST: u32 = 20_000;
    const SPAN: u32 = 12_000;
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = std::process::id().wrapping_mul(97) % SPAN;
    for _ in 0..SPAN {
        let turn = u32::from(NEXT.fetch_add(1, Ordering::Relaxed));
        let port = u16::try_from(FIRST + (start + turn) % SPAN).unwrap();
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    panic!("no free port in {FIRST}..{}", FIRST + SPAN);
}

/// `serve` on `home`, once its socket answers.
pub(crate) async fn serve(home: &Home) -> Child {
    let child = daemon(home, &["serve"]).spawn().unwrap();
    let socket = home.path().join("daemon.sock");
    tokio::time::timeout(WITHIN, async {
        while UnixStream::connect(&socket).await.is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    child
}

/// One plain request, and the status and body it was answered.
pub(crate) async fn plain(stream: impl AsyncRead + AsyncWrite + Unpin, request: &str) -> String {
    let mut stream = stream;
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    tokio::time::timeout(WITHIN, stream.read_to_end(&mut answer))
        .await
        .unwrap()
        .unwrap();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split(' ').nth(1).unwrap_or("?").to_owned();
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    format!("{status} {body}")
}

pub(crate) fn get(path: &str, headers: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n{headers}connection: close\r\n\r\n")
}

/// The upgrade's headers; the key is RFC 6455's own sample ("the sample nonce"), not a secret.
pub(crate) fn upgrade_headers() -> &'static str {
    "upgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n" // gitleaks:allow
}

pub(crate) type Socket<S> = tokio_tungstenite::WebSocketStream<S>;

/// A WebSocket on `stream` at `url` with `headers`; its `initialize` answered.
pub(crate) async fn open<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    url: &str,
    headers: &[(&'static str, &str)],
) -> Socket<S> {
    let mut request = url.into_client_request().unwrap();
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    let (mut socket, _) = tokio_tungstenite::client_async(request, stream)
        .await
        .unwrap();
    let initialize = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":2,"capabilities":{},"info":{"name":"listen-test","version":"0"}}}"#;
    socket.send(Message::text(initialize)).await.unwrap();
    let answer = tokio::time::timeout(WITHIN, socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        answer.to_text().unwrap().contains("\"protocolVersion\":2"),
        "{answer}"
    );
    socket
}

/// How a socket ends: its close code and reason.
pub(crate) async fn closed<S: AsyncRead + AsyncWrite + Unpin>(mut socket: Socket<S>) -> String {
    let ended = tokio::time::timeout(WITHIN, async {
        while let Some(message) = socket.next().await {
            if let Ok(Message::Close(frame)) = message {
                return frame.map_or("none".to_owned(), |frame| {
                    format!("{} {}", u16::from(frame.code), frame.reason)
                });
            }
        }
        "ended".to_owned()
    });
    ended.await.unwrap()
}

/// `access.log`'s lines, each without its moment, once it holds `want` lines.
pub(crate) async fn access_log(home: &Path, want: usize) -> Vec<String> {
    let path = home.join("access.log");
    let read = || {
        std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .map(|line| {
                line.split_once(",\"event\"")
                    .map_or(line, |(_, rest)| rest)
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    tokio::time::timeout(WITHIN, async {
        while read().len() < want {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("access.log: {:?}", read()));
    read()
}

pub(crate) async fn stop(mut serve: Child) {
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

/// A connection to `port` on this machine, once the daemon listens there (the socket answers
/// first, the port is taken right after).
pub(crate) async fn tcp(port: u16) -> TcpStream {
    tokio::time::timeout(WITHIN, async {
        loop {
            if let Ok(stream) = TcpStream::connect(("127.0.0.1", port)).await {
                return stream;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap()
}

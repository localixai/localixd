//! A server on 127.0.0.1 for the adapter's tests: each path answered from its routes (404 for
//! any other), after the delay a reply asks for; it counts the requests and keeps the head of
//! each.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// One answer of the fake server.
#[derive(Clone)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    /// How long the server waits before it answers.
    pub(crate) delay: Duration,
}

pub(crate) fn ok(body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status: 200,
        headers: Vec::new(),
        body: body.into(),
        delay: Duration::ZERO,
    }
}

/// A running server: its address, how many requests came, and the head of each as it came
/// (the first 64).
pub(crate) struct Server {
    pub(crate) base: String,
    pub(crate) asked: Arc<AtomicUsize>,
    #[allow(
        dead_code,
        reason = "fetch.rs counts requests; port.rs reads what they sent"
    )]
    pub(crate) heads: mpsc::Receiver<String>,
}

impl Server {
    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

/// A server answering each path from `routes`. It lives as long as the test's runtime.
pub(crate) async fn serve(routes: BTreeMap<&'static str, Reply>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let (sent, heads) = mpsc::channel(64);
    let (counted, routes) = (Arc::clone(&asked), Arc::new(routes));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (routes, counted, sent) = (Arc::clone(&routes), Arc::clone(&counted), sent.clone());
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let Ok(read) = socket.read(&mut buffer).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    request.extend_from_slice(&buffer[..read]);
                }
                counted.fetch_add(1, Ordering::SeqCst);
                let head = String::from_utf8_lossy(&request).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("/").to_owned();
                let _kept = sent.try_send(head);
                let reply = routes.get(path.as_str()).cloned().unwrap_or(Reply {
                    status: 404,
                    headers: Vec::new(),
                    body: b"not found".to_vec(),
                    delay: Duration::ZERO,
                });
                tokio::time::sleep(reply.delay).await;
                let mut head = format!("HTTP/1.1 {} X\r\nconnection: close\r\n", reply.status);
                if !reply
                    .headers
                    .iter()
                    .any(|(name, _)| name == "content-length")
                {
                    let _ = write!(head, "content-length: {}\r\n", reply.body.len());
                }
                for (name, value) in &reply.headers {
                    let _ = write!(head, "{name}: {value}\r\n");
                }
                head.push_str("\r\n");
                let _sent = socket.write_all(head.as_bytes()).await;
                let _sent = socket.write_all(&reply.body).await;
                let _shut = socket.shutdown().await;
            });
        }
    });
    Server { base, asked, heads }
}

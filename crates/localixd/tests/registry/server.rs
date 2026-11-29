//! A server on this machine answering each path with its bytes, 404 for any other, counting
//! what it was asked (the Bun daemon's `fakeFetch`).

use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// A running server: its address and how many requests came.
pub(crate) struct Server {
    pub(crate) base: String,
    asked: Arc<AtomicUsize>,
}

impl Server {
    pub(crate) fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

pub(crate) async fn serve(routes: BTreeMap<String, Vec<u8>>) -> Server {
    serve_with(|_base| routes).await
}

/// A server whose routes are made from its own address (a document that names its tarball).
pub(crate) async fn serve_with(routes: impl FnOnce(&str) -> BTreeMap<String, Vec<u8>>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let (counted, routes) = (Arc::clone(&asked), Arc::new(routes(&base)));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (routes, counted) = (Arc::clone(&routes), Arc::clone(&counted));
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
                let line = String::from_utf8_lossy(&request).into_owned();
                let path = line.split(' ').nth(1).unwrap_or("/").to_owned();
                let (status, body) = routes
                    .get(&path)
                    .map_or((404, b"not found".to_vec()), |body| (200, body.clone()));
                let head = format!(
                    "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                    body.len()
                );
                let _sent = socket.write_all(head.as_bytes()).await;
                let _sent = socket.write_all(&body).await;
                let _shut = socket.shutdown().await;
            });
        }
    });
    Server { base, asked }
}

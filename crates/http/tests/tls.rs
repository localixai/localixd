//! Trust is the system's alone (root `Cargo.toml`, P6): an HTTPS server whose certificate no CA
//! of the system's store signed is refused at the handshake, as the link's `wss` is
//! (`localixd-transport`'s `tests/transport/wss.rs`). The certificate is the transport's
//! self-signed fixture for `localhost`.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

use std::sync::Arc;
use std::time::Duration;

use localixd_http::Client;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_the_system_does_not_trust_is_refused() {
    let fixtures = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../transport/tests/transport/fixtures"
    );
    let cert =
        CertificateDer::from(std::fs::read(format!("{fixtures}/self-signed.crt.der")).unwrap());
    let key =
        PrivateKeyDer::try_from(std::fs::read(format!("{fixtures}/self-signed.key.der")).unwrap())
            .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (told, mut handshook) = mpsc::channel(1);
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let _ = told.send(acceptor.accept(tcp).await.is_ok()).await;
    });
    let refused = Client::new(Duration::from_secs(10))
        .get(&format!("https://localhost:{port}/registry.json"), 1024)
        .await
        .unwrap_err();
    let said = format!("{refused:?}");
    assert!(said.contains("ertificate"), "{said}");
    assert_eq!(
        handshook.recv().await,
        Some(false),
        "the server saw a TLS handshake refused"
    );
}

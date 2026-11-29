//! The link out against a WebSocket server on 127.0.0.1: the bearer and the report's headers arrive on the upgrade, a refused
//! upgrade gives its status, a stream carries binary frames both ways and closes 1003 on text and
//! 1008 past its bound, pings are heard on the link and answered, a connection that ends without
//! a close frame is `closed (1006)`, a sender waits on a peer that does not read, `ws://` is
//! dialled only to this machine, and `wss://` is TLS checked against Mozilla's roots.

use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_transport::{
    ControlEvent, DialError, DialTo, MOST_BUFFERED, StreamEnd, dial_control, dial_stream,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{HeaderMap, StatusCode};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

/// A connection the server accepted: the upgrade's headers and the socket.
struct Accepted {
    headers: HeaderMap,
    socket: WebSocketStream<TcpStream>,
}

/// A server on 127.0.0.1 that upgrades every connection, or refuses each with `refuse`.
async fn serve(refuse: Option<u16>) -> (String, mpsc::Receiver<Accepted>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/link", listener.local_addr().unwrap());
    let (told, accepted) = mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let told = told.clone();
            tokio::spawn(async move {
                let mut heard = HeaderMap::new();
                #[expect(
                    clippy::result_large_err,
                    reason = "tungstenite's accept callback returns its own ErrorResponse"
                )]
                let callback = |request: &Request, answer: Response| {
                    heard = request.headers().clone();
                    let Some(status) = refuse else {
                        return Ok(answer);
                    };
                    let mut no = ErrorResponse::new(None);
                    *no.status_mut() = StatusCode::from_u16(status).unwrap();
                    Err(no)
                };
                if let Ok(socket) = tokio_tungstenite::accept_hdr_async(tcp, callback).await {
                    let _ = told
                        .send(Accepted {
                            headers: heard,
                            socket,
                        })
                        .await;
                }
            });
        }
    });
    (url, accepted)
}

fn to<'a>(url: &'a str, headers: &'a [(&'static str, String)], most: usize) -> DialTo<'a> {
    DialTo {
        url,
        bearer: "the-link-token",
        headers,
        most,
    }
}

async fn closed_with(socket: &mut WebSocketStream<TcpStream>) -> u16 {
    loop {
        match socket.next().await.unwrap().unwrap() {
            Message::Close(Some(CloseFrame { code, .. })) => return code.into(),
            Message::Close(None) => return 1005,
            Message::Text(_)
            | Message::Binary(_)
            | Message::Ping(_)
            | Message::Pong(_)
            | Message::Frame(_) => {}
        }
    }
}

#[tokio::test]
async fn the_bearer_and_headers_arrive_and_a_frame_crosses_both_ways() {
    let (url, mut accepted) = serve(None).await;
    let report = [("x-localix-machine", "a machine".to_owned())];
    let stream = dial_stream(to(&url, &report, 1024)).await.unwrap();
    let Accepted {
        headers,
        mut socket,
    } = accepted.recv().await.unwrap();
    assert_eq!(headers["authorization"], "Bearer the-link-token");
    assert_eq!(headers["x-localix-machine"], "a machine");
    let (mut sender, mut frames) = stream.split();
    socket
        .send(Message::Ping(b"alive".to_vec().into()))
        .await
        .unwrap();
    socket
        .send(Message::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    assert_eq!(
        frames.next().await.unwrap(),
        vec![1, 2, 3],
        "the ping never surfaced"
    );
    sender.send(vec![4, 5]).await.unwrap();
    loop {
        match socket.next().await.unwrap().unwrap() {
            Message::Binary(bytes) => break assert_eq!(&bytes[..], [4, 5]),
            Message::Pong(said) => assert_eq!(&said[..], b"alive"),
            other @ (Message::Text(_)
            | Message::Ping(_)
            | Message::Close(_)
            | Message::Frame(_)) => panic!("{other:?}"),
        }
    }
    sender.close(4400, "e2e_failed").await;
    assert_eq!(closed_with(&mut socket).await, 4400);
    assert_eq!(frames.next().await, None);
    let here = StreamEnd::Here {
        code: 4400,
        reason: "e2e_failed".to_owned(),
    };
    assert_eq!(frames.ended(), Some(here));
}

#[tokio::test]
async fn a_refused_upgrade_gives_its_status() {
    for status in [401, 400] {
        let (url, _accepted) = serve(Some(status)).await;
        let refused = dial_control(to(&url, &[], 1024)).await.unwrap_err();
        assert_eq!(refused, DialError::Refused { status });
        assert_eq!(
            refused.to_string(),
            format!("the service answered {status}")
        );
    }
}

#[tokio::test]
async fn a_text_frame_on_a_stream_closes_it_1003_and_one_past_its_bound_1008() {
    let (url, mut accepted) = serve(None).await;
    for (sent, code, reason) in [
        (Message::text("{}"), 1003, "binary frames only"),
        (
            Message::Binary(vec![0; 17].into()),
            1008,
            "message too large",
        ),
    ] {
        let (_sender, mut frames) = dial_stream(to(&url, &[], 16)).await.unwrap().split();
        let mut socket = accepted.recv().await.unwrap().socket;
        socket.send(sent).await.unwrap();
        assert_eq!(frames.next().await, None);
        let here = StreamEnd::Here {
            code,
            reason: reason.to_owned(),
        };
        assert_eq!(frames.ended(), Some(here));
        assert_eq!(closed_with(&mut socket).await, code);
    }
}

#[tokio::test]
async fn the_link_hears_text_and_pings_and_ends_in_the_bun_daemons_words() {
    let (url, mut accepted) = serve(None).await;
    let mut link = dial_control(to(&url, &[], 1024)).await.unwrap();
    let mut socket = accepted.recv().await.unwrap().socket;
    socket
        .send(Message::text(r#"{"open":"stream-0001"}"#))
        .await
        .unwrap();
    socket.send(Message::Ping(Vec::new().into())).await.unwrap();
    assert_eq!(
        link.next().await,
        ControlEvent::Text(r#"{"open":"stream-0001"}"#.to_owned())
    );
    assert_eq!(link.next().await, ControlEvent::Heard);
    socket
        .close(Some(CloseFrame {
            code: 4000.into(),
            reason: "".into(),
        }))
        .await
        .unwrap();
    assert_eq!(
        link.next().await,
        ControlEvent::Ended("closed (4000)".to_owned())
    );
    assert_eq!(
        link.next().await,
        ControlEvent::Ended("closed (4000)".to_owned())
    );
    link.terminate();

    let mut link = dial_control(to(&url, &[], 1024)).await.unwrap();
    drop(accepted.recv().await.unwrap().socket);
    assert_eq!(
        link.next().await,
        ControlEvent::Ended("closed (1006)".to_owned())
    );
}

#[tokio::test]
async fn a_sender_waits_on_a_peer_that_does_not_read() {
    let (url, mut accepted) = serve(None).await;
    let (mut sender, _frames) = dial_stream(to(&url, &[], 1024)).await.unwrap().split();
    let _unread = accepted.recv().await.unwrap().socket;
    let frame = vec![7; 1 << 20];
    let mut sent = 0usize;
    while tokio::time::timeout(Duration::from_millis(300), sender.send(frame.clone()))
        .await
        .is_ok()
    {
        sent += frame.len();
        assert!(
            sent < 16 * MOST_BUFFERED,
            "{sent} bytes sent to a peer that reads none"
        );
    }
}

#[tokio::test]
async fn plain_ws_is_dialled_only_to_this_machine() {
    let refused = dial_control(to("ws://example.com/link", &[], 1024))
        .await
        .unwrap_err();
    let DialError::Failed(said) = refused else {
        panic!("{refused:?}")
    };
    assert!(said.contains("only wss://"), "{said}");
}

#[tokio::test]
async fn wss_is_tls_and_a_certificate_the_system_does_not_trust_is_refused() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/transport/fixtures");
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
    let url = format!("wss://localhost:{port}/link");
    let refused = dial_control(to(&url, &[], 1024)).await.unwrap_err();
    let DialError::Failed(said) = refused else {
        panic!("{refused:?}")
    };
    assert!(said.contains("certificate"), "{said}");
    assert_eq!(
        handshook.recv().await,
        Some(false),
        "the server saw a TLS handshake refused"
    );
}

//! The transports as lines: a line out is a line in on the other end, a line past the bound ends
//! the connection, and the Unix socket claims its path (0600, a stale one replaced, a live one
//! refused), carries text frames as lines both ways, and is gone when dropped.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

mod wss;

use std::os::unix::fs::PermissionsExt as _;

use futures::{SinkExt as _, StreamExt as _};
use localixd_transport::{Socket, TransportError, over, read_request};

#[tokio::test]
async fn lines_cross_a_pipe_and_a_line_past_the_bound_ends_it() {
    let (near, far) = tokio::io::duplex(1024);
    let (near_read, near_write) = tokio::io::split(near);
    let (far_read, far_write) = tokio::io::split(far);
    let (mut to_far, _from_far) = over(near_read, near_write, 16);
    let (_to_near, mut at_far) = over(far_read, far_write, 16);
    to_far.send("{\"a\":1}".to_owned()).await.unwrap();
    assert_eq!(at_far.next().await.unwrap().unwrap(), "{\"a\":1}");
    to_far.send("x".repeat(64)).await.unwrap();
    let error = at_far.next().await.unwrap().unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[tokio::test]
async fn the_socket_is_private_carries_text_frames_and_is_gone_when_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("home").join("daemon.sock");
    let socket = Socket::claim(&path).await.unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let client = tokio::spawn({
        let path = path.clone();
        async move {
            let (mut to, mut from) = Socket::connect(&path, 1024).await.unwrap();
            to.send("{\"hello\":1}".to_owned()).await.unwrap();
            from.next().await.unwrap().unwrap()
        }
    });
    let request = read_request(socket.accept().await.unwrap()).await.unwrap();
    assert_eq!(request.head().path(), "/acp");
    assert!(request.head().is_upgrade());
    let (mut to, mut from) = request.upgrade(1024, &[], None).await.unwrap();
    assert_eq!(from.next().await.unwrap().unwrap(), "{\"hello\":1}");
    to.send("{\"back\":2}".to_owned()).await.unwrap();
    assert_eq!(client.await.unwrap(), "{\"back\":2}");

    // A live daemon is refused (the probe is a connection of its own, so it comes last).
    let own = Some(std::process::id());
    assert!(matches!(
        Socket::claim(&path).await,
        Err(TransportError::Running { pid, .. }) if pid == own
    ));
    let mode = std::fs::metadata(path.with_extension("pid"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(
        mode & 0o777,
        0o600,
        "the pid file is the owner's alone (S4)"
    );
    assert_eq!(
        Socket::holder(&path).await.unwrap(),
        Some(localixd_transport::Holder { pid: own })
    );
    drop(socket);
    assert!(!path.exists());
    assert_eq!(
        Socket::holder(&path).await.unwrap(),
        None,
        "nothing answers"
    );
    std::fs::write(&path, "not a socket").unwrap();
    assert!(matches!(
        Socket::claim(&path).await,
        Err(TransportError::NotASocket(_))
    ));
}

/// Claims made at once never both bind (S4): one holds the socket, every other finds it running.
#[tokio::test]
async fn of_claims_at_once_exactly_one_binds() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("daemon.sock");
    let claims: Vec<_> = (0..8)
        .map(|_| {
            let path = path.clone();
            tokio::spawn(async move { Socket::claim(&path).await })
        })
        .collect();
    let mut held = Vec::new();
    for claim in claims {
        match claim.await.unwrap() {
            Ok(socket) => held.push(socket),
            Err(TransportError::Running { .. }) => {}
            Err(other) => panic!("{other}"),
        }
    }
    assert_eq!(held.len(), 1);
}

//! `serve`'s listeners: the Unix socket, and the TCP port its flags or `daemon.toml` set
//! (`--listen`, `[listen] tcp`; [`bound`]). A TCP connection whose peer the decided port does not
//! admit (`Port::admits`: this machine, or the allow list) is closed before its request is read.
//! Each other connection's request is read on a task of its own, decided by the gate
//! ([`gate`]) as the files say at that moment (a fact read at use, no copy kept fresh by a timer),
//! then answered or upgraded and handed to the shell as its device, with a word that makes its
//! close a revocation's (`4403`). Tickets are kept by one task, the only owner of them (P2).

mod bound;
mod gate;
mod owner;
mod tickets;

pub use bound::bind;
pub use owner::owner_token;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;

use localixd_config::daemon::Port;
use localixd_core::{Level, Log};
use localixd_transport::{CLIENT_MESSAGE_BYTES, Head, Request, Socket, Tcp, read_request};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::access_log::{AccessEvent, Via};
use crate::adapters::{Accepted, Mailbox};
use crate::devices::AccessView;
use crate::log::Logger;
use crate::shell::Mail;
use gate::{Decision, Gate, Way};
use tickets::Tickets;

/// Requests waiting for the gate before a listener waits to send one more (S6).
const GATE_QUEUE: usize = 64;

/// What the listeners need.
#[derive(Debug, Clone)]
pub struct ListenSetup {
    /// The daemon's folder.
    pub home: PathBuf,
    /// Its environment (`HOME` for `~` in `access.toml`).
    pub env: BTreeMap<String, String>,
    /// The log and `access.log`.
    pub log: Logger,
    /// The shell's mailbox, where a connection let in is handed.
    pub mailbox: Mailbox,
    /// Pages, beyond the listener's own, that may connect.
    pub allowed: Vec<String>,
    /// The owner's token (`token`, made at the first `serve`) by its SHA-256 in hex.
    pub owner: String,
}

/// One request for the gate, and where its decision goes.
struct Ask {
    way: Way,
    head: Head,
    reply: oneshot::Sender<Decision>,
}

/// 32 random bytes in URL-safe base64.
fn random_text() -> Option<String> {
    let mut bytes = [0_u8; 32];
    localixd_e2e::random(&mut bytes).ok()?;
    Some(crate::devices::base64url(&bytes))
}

/// A connection's id, a random UUID (v4), sent as `acp-connection-id` on its `101`.
fn connection_id() -> String {
    let mut bytes = [0_u8; 16];
    if localixd_e2e::random(&mut bytes).is_err() {
        return String::new();
    }
    let [a, b] = [6, 8];
    if let Some(byte) = bytes.get_mut(a) {
        *byte = (*byte & 0x0f) | 0x40;
    }
    if let Some(byte) = bytes.get_mut(b) {
        *byte = (*byte & 0x3f) | 0x80;
    }
    let hex = crate::devices::encode_hex(&bytes);
    let part = |from: usize, to: usize| hex.get(from..to).unwrap_or_default().to_owned();
    format!(
        "{}-{}-{}-{}-{}",
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    )
}

/// The gate's task: each request decided as the files say now, the tickets its own.
async fn keep_gate(setup: ListenSetup, mut asks: mpsc::Receiver<Ask>) {
    let started = Instant::now();
    let mut tickets = Tickets::default();
    while let Some(ask) = asks.recv().await {
        let (home, env) = (setup.home.clone(), setup.env.clone());
        let read = tokio::task::spawn_blocking(move || crate::devices::read_view(&home, &env));
        // A file that does not read lets nobody in (every grant missing), and is said.
        let view = match read.await {
            Ok(Ok(view)) => view,
            Ok(Err(error)) => {
                let said = Log::new(Level::Warn, "access.unreadable").with("error", error);
                setup.log.write(&said);
                AccessView::default()
            }
            Err(_) => AccessView::default(),
        };
        let gate = Gate {
            way: ask.way,
            allowed: &setup.allowed,
            view: &view,
            owner: &setup.owner,
        };
        let now = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let decision = gate.decide(&ask.head, &mut tickets, now, &mut random_text);
        drop(ask.reply.send(decision));
    }
}

/// One accepted connection: its request read, decided, then answered or let in.
async fn serve_one<S>(stream: S, way: Way, gate: mpsc::Sender<Ask>, setup: ListenSetup)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let via = match way {
        Way::Socket => Via::Socket,
        Way::Tcp(_) => Via::Tcp,
    };
    let Ok(request): Result<Request<S>, _> = read_request(stream).await else {
        return;
    };
    let (reply, decided) = oneshot::channel();
    let head = request.head().clone();
    if gate.send(Ask { way, head, reply }).await.is_err() {
        return;
    }
    let Ok(decision) = decided.await else {
        return;
    };
    let grant = match decision {
        Decision::Answer(response) => return drop(request.respond(&response).await),
        Decision::Refused {
            response,
            status,
            reason,
        } => {
            setup.log.access(&AccessEvent::Refused {
                via,
                status: Some(status),
                reason: reason.to_owned(),
            });
            return drop(request.respond(&response).await);
        }
        Decision::Upgrade(grant) => grant,
    };
    let (revoke, revoked) = oneshot::channel();
    let id = connection_id();
    let headers = [("acp-connection-id", id.as_str())];
    let lines = match request
        .upgrade(CLIENT_MESSAGE_BYTES, &headers, Some(revoked))
        .await
    {
        Ok(lines) => lines,
        Err(error) => {
            let said = Log::new(Level::Warn, "listen.upgrade_failed").with("error", error);
            return setup.log.write(&said);
        }
    };
    setup.log.access(&AccessEvent::Connect {
        device: grant.device.to_string(),
        via,
    });
    let accepted = Accepted {
        lines,
        grant,
        ends_daemon: false,
        revoke: Some(revoke),
        listener: true,
    };
    drop(setup.mailbox.send(Mail::Open(accepted)).await);
}

/// A TCP peer the port does not admit, closed unread: said in the log with its address and in
/// `access.log` (S7: nothing it sent is read, so nothing of it is said).
fn turned_away(log: Logger, peer: SocketAddr) {
    let reason = "address not allowed";
    let said = Log::new(Level::Warn, "tcp.refused")
        .with("peer", peer.ip())
        .with("reason", reason);
    log.write(&said);
    log.access(&AccessEvent::Refused {
        via: Via::Tcp,
        status: None,
        reason: reason.to_owned(),
    });
}

/// What listens: stopped when dropped (the socket's file removed with it).
#[derive(Debug)]
pub struct Listening {
    tasks: JoinSet<()>,
}

impl Listening {
    /// Stops every listener and the gate.
    pub async fn stop(mut self) {
        self.tasks.abort_all();
        while self.tasks.join_next().await.is_some() {}
    }
}

/// Starts the gate and the listeners: the socket, and the TCP port when one is set, with the
/// decided port that says which peers it admits.
#[must_use]
fn start(socket: Socket, tcp: Option<(Tcp, Port)>, setup: &ListenSetup) -> Listening {
    let mut tasks = JoinSet::new();
    let (gate, asks) = mpsc::channel(GATE_QUEUE);
    tasks.spawn(keep_gate(setup.clone(), asks));
    let (on_socket, log) = (gate.clone(), setup.log);
    let socket_setup = setup.clone();
    tasks.spawn(async move {
        loop {
            match socket.accept().await {
                Ok(stream) => {
                    let (gate, setup) = (on_socket.clone(), socket_setup.clone());
                    tokio::spawn(serve_one(stream, Way::Socket, gate, setup));
                }
                Err(error) => {
                    log.write(&Log::new(Level::Warn, "socket.accept_failed").with("error", error));
                }
            }
        }
    });
    if let Some((tcp, decided)) = tcp {
        let port = tcp.port().unwrap_or(0);
        let tcp_setup = setup.clone();
        tasks.spawn(async move {
            loop {
                match tcp.accept().await {
                    Ok((_, peer)) if !decided.admits(peer.ip()) => turned_away(log, peer),
                    Ok((stream, _)) => {
                        let (gate, setup) = (gate.clone(), tcp_setup.clone());
                        tokio::spawn(serve_one(stream, Way::Tcp(port), gate, setup));
                    }
                    Err(error) => {
                        let said = Log::new(Level::Warn, "tcp.accept_failed").with("error", error);
                        log.write(&said);
                    }
                }
            }
        });
    }
    Listening { tasks }
}

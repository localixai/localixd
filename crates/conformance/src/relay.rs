//! A fake relay for the link's conformance: one listener on the loopback that serves a daemon as
//! a service speaking the link protocol does, `POST /daemon/pair`,
//! `GET /daemon/link` (bearer and `localix-machine` report), `/daemon/link/spare` and
//! `/daemon/link/<id>`, and gives a case the browser's end of each stream it carries. Like the
//! api it reads no frame; unlike it, it keeps every byte both ways (`seen`), can change, drop,
//! repeat or inject frames (`tamper`), and can go silent or half-close a link.
//!
//! Std threads and blocking sockets (test code, R5): an accept thread, a thread per socket, and
//! one hub thread that owns the state (`hub`), so nothing locks.

mod conn;
mod http;
mod hub;
mod stream;

pub use stream::StreamEnd;

use crate::Failure;
use hub::{Hub, Look, ToHub};
use serde_json::Value;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

/// How long an ask of the relay itself may take: it answers at once.
const ASK_WITHIN: Duration = Duration::from_secs(10);
/// How long a stream asked of a link waits for the daemon's dial.
const DIAL_WITHIN: Duration = Duration::from_secs(20);

/// Which way a frame crossed the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// From the browser to the daemon.
    ToDaemon,
    /// From the daemon to the browser.
    ToBrowser,
}

/// One frame as the relay saw it, before any tampering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The stream's number, from 1 ([`StreamEnd::number`]).
    pub stream: usize,
    /// Which way it went.
    pub way: Way,
    /// Its bytes.
    pub frame: Vec<u8>,
}

/// One upgrade a daemon asked for, and how the relay answered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dial {
    /// `/daemon/link`, `/daemon/link/spare` or `/daemon/link/<id>`.
    pub path: String,
    /// 101 when upgraded; else the refusal (401, 400, 403).
    pub status: u16,
    /// The machine's facts a link reported (`localix-machine`, decoded).
    pub machine: Option<Value>,
}

/// How a stream closed: the code and reason of its close frame (1006 with none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    /// The close code.
    pub code: u16,
    /// The reason, in the clear.
    pub reason: String,
}

/// What a browser's end hears next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// A binary frame from the daemon.
    Frame(Vec<u8>),
    /// The stream closed.
    Closed(Closed),
}

/// What the relay does with each frame of a stream: the frames it carries instead (none drops
/// it, two repeat or inject). The index counts that stream's frames of that way, from 0.
pub type Tamper = Arc<dyn Fn(Way, usize, &[u8]) -> Vec<Vec<u8>> + Send + Sync>;

/// The relay, serving until dropped.
#[derive(Debug)]
pub struct Relay {
    port: u16,
    token: String,
    hub: SyncSender<ToHub>,
    stop: Arc<AtomicBool>,
}

impl Relay {
    /// Starts a relay whose pairing answers `token`, the link's bearer credential.
    ///
    /// # Errors
    /// A [`Failure`] when the loopback cannot be listened on.
    pub fn start(token: &str) -> Result<Self, Failure> {
        let listener =
            TcpListener::bind("127.0.0.1:0").map_err(|error| Failure(format!("relay: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| Failure(format!("relay: {error}")))?
            .port();
        let (hub, heard) = sync_channel(4096);
        let state = Hub::new(format!("ws://127.0.0.1:{port}/daemon/link"), token.into());
        thread("relay-hub", move || state.run(&heard))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (accepting, stopping, credential) = (hub.clone(), Arc::clone(&stop), token.to_owned());
        thread("relay-accept", move || {
            let conns = AtomicU64::new(0);
            for socket in listener.incoming() {
                if stopping.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(socket) = socket else { continue };
                let conn = conns.fetch_add(1, Ordering::Relaxed);
                let (hub, token) = (accepting.clone(), credential.clone());
                let spawned = thread(&format!("relay-{conn}"), move || {
                    conn::serve(socket, conn, &token, &hub);
                });
                if let Err(Failure(why)) = spawned {
                    eprintln!("relay: {why}");
                }
            }
        })?;
        Ok(Self {
            port,
            token: token.into(),
            hub,
            stop,
        })
    }

    /// The service's address, as `localixd link --service` takes it.
    #[must_use]
    pub fn service(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The link's address, as `[link] url` names it.
    #[must_use]
    pub fn link_url(&self) -> String {
        format!("ws://127.0.0.1:{}/daemon/link", self.port)
    }

    /// The link's bearer credential.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Answers every later pairing `status` with `body` instead of the link.
    pub fn refuse_pairing(&self, status: u16, body: &Value) {
        let _stopped = self
            .hub
            .send(ToHub::RefusePairing(status, body.to_string()));
    }

    /// Sets the tamper hook of every stream opened from now on (`None`: carry as they are).
    pub fn tamper(&self, tamper: Option<Tamper>) {
        let _stopped = self.hub.send(ToHub::Tamper(tamper));
    }

    /// Waits until the daemon has linked `n` times (each an admitted `GET /daemon/link`).
    ///
    /// # Errors
    /// A [`Failure`] saying how many links came when `within` passed first.
    pub fn wait_link(&self, n: usize, within: Duration) -> Result<(), Failure> {
        let (reply, answered) = sync_channel(1);
        self.ask(ToHub::WaitLinks(n, reply))?;
        answered.recv_timeout(within).map_err(|error| {
            let dials = self.look().unwrap_or_default().dials;
            Failure(format!(
                "link {n} not dialled in {within:?} ({error}); dials: {dials:?}"
            ))
        })
    }

    /// The links admitted so far.
    #[must_use]
    pub fn links_dialled(&self) -> usize {
        self.look().map_or(0, |look| look.links)
    }

    /// Every upgrade a daemon asked for, in order.
    #[must_use]
    pub fn dials(&self) -> Vec<Dial> {
        self.look().unwrap_or_default().dials
    }

    /// Every pairing's body, in order.
    #[must_use]
    pub fn pairings(&self) -> Vec<Value> {
        self.look().unwrap_or_default().pairings
    }

    /// Every frame of every stream both ways, as the relay saw them.
    #[must_use]
    pub fn seen(&self) -> Vec<Seen> {
        self.look().unwrap_or_default().seen
    }

    /// A browser's stream: the held spare when there is one, else `{"open": "<id>"}` on the
    /// newest link, and the daemon's dial of it.
    ///
    /// # Errors
    /// A [`Failure`] when no link is up or the daemon does not dial in time.
    pub fn stream(&self) -> Result<StreamEnd, Failure> {
        self.stream_on(None)
    }

    /// A browser's stream asked of the `link`-th link dialled (from 1), never on a spare: for a
    /// case with two daemons linked by one credential.
    ///
    /// # Errors
    /// As [`Relay::stream`].
    pub fn stream_via(&self, link: usize) -> Result<StreamEnd, Failure> {
        self.stream_on(Some(link))
    }

    fn stream_on(&self, via: Option<usize>) -> Result<StreamEnd, Failure> {
        let (reply, answered) = sync_channel(1);
        self.ask(ToHub::Stream(via, reply))?;
        let parts = answered
            .recv_timeout(DIAL_WITHIN)
            .map_err(|error| Failure(format!("no stream dialled in {DIAL_WITHIN:?}: {error}")))?
            .map_err(|why| Failure(format!("no stream: {why}")))?;
        Ok(StreamEnd::new(parts, self.hub.clone()))
    }

    /// Every socket open now goes quiet: no pings, nothing read or answered, the TCP connection
    /// kept (no FIN). Sockets dialled later are served as before.
    pub fn go_silent(&self) {
        let _stopped = self.hub.send(ToHub::Silent);
    }

    /// Every open link's TCP write side shut (a FIN) with no close frame.
    pub fn half_close(&self) {
        let _stopped = self.hub.send(ToHub::HalfClose);
    }

    /// Every open link closed with `code`.
    pub fn close_link(&self, code: u16) {
        let _stopped = self.hub.send(ToHub::CloseLink(code));
    }

    fn look(&self) -> Result<Look, Failure> {
        let (reply, answered) = sync_channel(1);
        self.ask(ToHub::Look(reply))?;
        answered
            .recv_timeout(ASK_WITHIN)
            .map_err(|error| Failure(format!("the relay did not answer: {error}")))
    }

    fn ask(&self, message: ToHub) -> Result<(), Failure> {
        self.hub
            .send(message)
            .map_err(|error| Failure(format!("the relay has stopped: {error}")))
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _stopped = self.hub.send(ToHub::Stop);
        // The accept thread wakes on one more connection and sees the stop.
        let _woken = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// Checks one ACP message a browser opened from a stream against the official v2 schema, as the
/// stdio cases' messages are (`answering`: the method it answers, when it is an answer).
#[must_use]
pub fn acp_v2_mismatches(message: &Value, answering: Option<&str>) -> Vec<String> {
    crate::schema::acp_v2().mismatches(message, answering)
}

/// A named thread.
fn thread(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), Failure> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(body)
        .map(drop)
        .map_err(|error| Failure(format!("{name}: {error}")))
}

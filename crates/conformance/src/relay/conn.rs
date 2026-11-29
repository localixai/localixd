//! One socket of the fake relay, on a thread of its own: the request routed as the api routes it
//! (site/content/docs/link.md, "The parts"), then, once upgraded, its WebSocket read and written by this
//! thread alone, told what to do by the hub, pinged when quiet as the api pings.

use super::http::{Head, answer, machine, switch};
use super::hub::{Attached, Command, Socket, ToHub, lost};
use super::{Closed, Dial, Received, Seen, Way};
use std::io::ErrorKind;
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::{Role, WebSocket};
use tungstenite::{Error, Message};

/// The api pings a socket quiet for this long (site/content/docs/link.md, "Liveness").
const PING_AFTER: Duration = Duration::from_secs(24);
/// How long one read waits before the thread looks at its commands again.
const READ_STEP: Duration = Duration::from_millis(10);
/// How long a request's head may take to come.
const HEAD_WITHIN: Duration = Duration::from_secs(10);

/// Where an upgrade goes.
enum Route {
    Link,
    Spare,
    Stream(String),
}

/// Serves one accepted connection to its end.
pub(super) fn serve(mut socket: TcpStream, conn: u64, token: &str, hub: &SyncSender<ToHub>) {
    // A socket whose options cannot be set is served with the defaults.
    let _defaults = socket.set_read_timeout(Some(HEAD_WITHIN));
    let _nagle = socket.set_nodelay(true);
    let Some(head) = Head::read(&mut socket) else {
        return;
    };
    if head.method == "POST" && head.path == "/daemon/pair" {
        return pair(&mut socket, &head, hub);
    }
    let Some(route) = route(&head.path) else {
        return answer(&mut socket, 404, "");
    };
    let dialled = |status: u16, machine| {
        let path = head.path.clone();
        let _gone = hub.send(ToHub::Dialled(Dial {
            path,
            status,
            machine,
        }));
    };
    if head.header("authorization") != Some(&format!("Bearer {token}")) {
        dialled(401, None);
        return answer(&mut socket, 401, "");
    }
    let (commands, told) = sync_channel(1024);
    let (socket_kind, attached) = match route {
        Route::Link => {
            let Some(facts) = machine(head.header("localix-machine")) else {
                dialled(400, None);
                return answer(&mut socket, 400, "");
            };
            dialled(101, Some(facts));
            (Some(Socket::Link), None)
        }
        Route::Spare => {
            dialled(101, None);
            (Some(Socket::Spare), None)
        }
        Route::Stream(id) => {
            let (reply, answered) = sync_channel(1);
            let claim = ToHub::Claim {
                id,
                conn,
                commands: commands.clone(),
                reply,
            };
            let attached = hub
                .send(claim)
                .ok()
                .and_then(|()| answered.recv_timeout(HEAD_WITHIN).ok())
                .flatten();
            let Some(attached) = attached else {
                dialled(403, None);
                return answer(&mut socket, 403, "");
            };
            dialled(101, None);
            (None, Some(attached))
        }
    };
    if !switch(&mut socket, &head) {
        return;
    }
    if let Some(socket_kind) = socket_kind {
        let up = ToHub::Up {
            conn,
            socket: socket_kind,
            commands,
        };
        if hub.send(up).is_err() {
            return;
        }
    }
    let _defaults = socket.set_read_timeout(Some(READ_STEP));
    let ws = WebSocket::from_raw_socket(socket, Role::Server, None);
    Upgraded::new(ws, hub, attached).run(&told);
    let _stopped = hub.send(ToHub::Gone(conn));
}

/// Where an upgrade of `path` goes, if anywhere.
fn route(path: &str) -> Option<Route> {
    match path.strip_prefix("/daemon/link")? {
        "" => Some(Route::Link),
        "/spare" => Some(Route::Spare),
        rest => rest
            .strip_prefix('/')
            .filter(|id| !id.is_empty())
            .map(|id| Route::Stream(id.into())),
    }
}

/// `POST /daemon/pair`: the body kept, and the answer the hub gives.
fn pair(socket: &mut TcpStream, head: &Head, hub: &SyncSender<ToHub>) {
    let body = head
        .body(socket)
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default();
    let (reply, answered) = sync_channel(1);
    let answered = hub
        .send(ToHub::Pair { body, reply })
        .ok()
        .and_then(|()| answered.recv_timeout(HEAD_WITHIN).ok());
    let (status, text) = answered.unwrap_or_else(|| (500, String::new()));
    answer(socket, status, &text);
}

/// An upgraded socket and what it carries.
struct Upgraded<'a> {
    ws: WebSocket<TcpStream>,
    hub: &'a SyncSender<ToHub>,
    attached: Option<Attached>,
    /// What the daemon sent on a spare before a browser took it.
    early: Vec<Vec<u8>>,
    /// Frames delivered toward the browser, the tamper's index.
    delivered: usize,
    silent: bool,
    writable: bool,
    closed_told: bool,
    last: Instant,
}

impl<'a> Upgraded<'a> {
    fn new(
        ws: WebSocket<TcpStream>,
        hub: &'a SyncSender<ToHub>,
        attached: Option<Attached>,
    ) -> Self {
        Self {
            ws,
            hub,
            attached,
            early: Vec::new(),
            delivered: 0,
            silent: false,
            writable: true,
            closed_told: false,
            last: Instant::now(),
        }
    }

    fn run(mut self, told: &Receiver<Command>) {
        loop {
            loop {
                match told.try_recv() {
                    Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
                    Ok(command) => self.obey(command),
                    Err(TryRecvError::Empty) => break,
                }
            }
            if self.silent {
                // Nothing read, nothing answered: only a stop ends it, and the socket with it.
                match told.recv_timeout(Duration::from_secs(1)) {
                    Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(_) | Err(RecvTimeoutError::Timeout) => continue,
                }
            }
            if !self.read_once() {
                return;
            }
            if self.writable && self.last.elapsed() >= PING_AFTER {
                self.write(Message::Ping(Vec::new().into()));
            }
            if self.writable {
                // Pongs and close answers go out here; a socket gone is found by the next read.
                let _later = self.ws.flush();
            }
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Binary(frame) => self.write(Message::Binary(frame.into())),
            Command::Text(text) => self.write(Message::Text(text.into())),
            Command::Close(code, reason) => {
                let frame = CloseFrame {
                    code: code.into(),
                    reason: reason.into(),
                };
                let _gone = self.ws.close(Some(frame));
            }
            Command::Silent => self.silent = true,
            Command::HalfClose => {
                self.writable = false;
                let _gone = self.ws.get_ref().shutdown(Shutdown::Write);
            }
            Command::Attach(attached) => {
                self.attached = Some(attached);
                for frame in std::mem::take(&mut self.early) {
                    self.deliver(frame);
                }
            }
            Command::Stop => {}
        }
    }

    fn write(&mut self, message: Message) {
        if self.writable {
            self.last = Instant::now();
            // A socket gone is found by the next read.
            let _gone = self.ws.send(message);
        }
    }

    /// One read; `false` once the socket is over.
    fn read_once(&mut self) -> bool {
        match self.ws.read() {
            Ok(Message::Binary(frame)) => {
                self.last = Instant::now();
                self.deliver(frame.to_vec());
            }
            Ok(Message::Close(frame)) => {
                self.last = Instant::now();
                let closed = frame.map_or(
                    Closed {
                        code: 1005,
                        reason: String::new(),
                    },
                    |frame| Closed {
                        code: frame.code.into(),
                        reason: frame.reason.to_string(),
                    },
                );
                self.tell(Received::Closed(closed));
            }
            Ok(Message::Text(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {
                self.last = Instant::now();
            }
            Err(Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                self.tell(lost());
                return false;
            }
        }
        true
    }

    /// A frame from the daemon toward the browser: seen, tampered with, carried.
    fn deliver(&mut self, frame: Vec<u8>) {
        let Some(attached) = &self.attached else {
            self.early.push(frame);
            return;
        };
        let _gone = self.hub.send(ToHub::Seen(Seen {
            stream: attached.stream,
            way: Way::ToBrowser,
            frame: frame.clone(),
        }));
        let index = self.delivered;
        self.delivered += 1;
        let out = match &attached.tamper {
            Some(tamper) => tamper(Way::ToBrowser, index, &frame),
            None => vec![frame],
        };
        for frame in out {
            let _left = attached.browser.send(Received::Frame(frame));
        }
    }

    /// The browser hears how the stream closed, once.
    fn tell(&mut self, closed: Received) {
        if self.closed_told {
            return;
        }
        self.closed_told = true;
        if let Some(attached) = &self.attached {
            let _left = attached.browser.send(closed);
        }
    }
}

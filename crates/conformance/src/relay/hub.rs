//! The relay's one owner of its state (P2 holds in test code too: no lock): every socket's thread
//! and every ask of a case is a message to this thread, and each ask is answered on its own
//! channel. It routes as the api does (site/content/docs/link.md, "Streams and the spare"): a browser's stream binds the spare when
//! one is held, else is asked of a link (`{"open": "<id>"}`) and joined when the daemon dials it.

use super::{Closed, Dial, Received, Seen, Tamper};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// What a socket's thread is told to do.
pub(super) enum Command {
    Binary(Vec<u8>),
    Text(String),
    Close(u16, String),
    /// Read nothing, answer nothing, send nothing; keep the TCP connection open.
    Silent,
    /// Shut the TCP write side (a FIN) with no close frame.
    HalfClose,
    /// A browser's stream is carried on this socket from now on (a spare taken).
    Attach(Attached),
    Stop,
}

/// A browser's end, as the daemon's socket of its stream delivers to it.
pub(super) struct Attached {
    pub(super) browser: SyncSender<Received>,
    pub(super) tamper: Option<Tamper>,
    pub(super) stream: usize,
}

/// What a case's stream end is made of.
pub(super) struct StreamParts {
    pub(super) stream: usize,
    pub(super) commands: SyncSender<Command>,
    pub(super) from_daemon: Receiver<Received>,
    pub(super) tamper: Option<Tamper>,
}

/// What a link socket or a spare is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Socket {
    Link,
    Spare,
}

/// Everything the hub hears.
pub(super) enum ToHub {
    Dialled(Dial),
    Up {
        conn: u64,
        socket: Socket,
        commands: SyncSender<Command>,
    },
    Claim {
        id: String,
        conn: u64,
        commands: SyncSender<Command>,
        reply: SyncSender<Option<Attached>>,
    },
    Gone(u64),
    Seen(Seen),
    Pair {
        body: Value,
        reply: SyncSender<(u16, String)>,
    },
    RefusePairing(u16, String),
    Tamper(Option<Tamper>),
    WaitLinks(usize, SyncSender<()>),
    Stream(Option<usize>, SyncSender<Result<StreamParts, String>>),
    Look(SyncSender<Look>),
    Silent,
    HalfClose,
    CloseLink(u16),
    Stop,
}

/// What a case reads of the relay at once.
#[derive(Debug, Clone, Default)]
pub(super) struct Look {
    pub(super) dials: Vec<Dial>,
    pub(super) links: usize,
    pub(super) seen: Vec<Seen>,
    pub(super) pairings: Vec<Value>,
}

/// A stream asked of a link, waiting for the daemon's dial.
struct Pending {
    attached: Attached,
    from_daemon: Receiver<Received>,
    reply: SyncSender<Result<StreamParts, String>>,
}

/// A link socket admitted, in dial order.
struct Link {
    conn: u64,
    commands: SyncSender<Command>,
    open: bool,
}

pub(super) struct Hub {
    link_url: String,
    token: String,
    refusal: Option<(u16, String)>,
    look: Look,
    links: Vec<Link>,
    spare: Option<(u64, SyncSender<Command>)>,
    conns: BTreeMap<u64, SyncSender<Command>>,
    pending: BTreeMap<String, Pending>,
    waiters: Vec<(usize, SyncSender<()>)>,
    tamper: Option<Tamper>,
    streams: usize,
}

impl Hub {
    pub(super) fn new(link_url: String, token: String) -> Self {
        Self {
            link_url,
            token,
            refusal: None,
            look: Look::default(),
            links: Vec::new(),
            spare: None,
            conns: BTreeMap::new(),
            pending: BTreeMap::new(),
            waiters: Vec::new(),
            tamper: None,
            streams: 0,
        }
    }

    /// Serves every message until the relay stops.
    pub(super) fn run(mut self, heard: &Receiver<ToHub>) {
        while let Ok(message) = heard.recv() {
            if !self.take(message) {
                break;
            }
        }
        for commands in self.conns.values() {
            // A socket already gone has nothing to stop.
            let _gone = commands.try_send(Command::Stop);
        }
    }

    /// One message; `false` once told to stop.
    fn take(&mut self, message: ToHub) -> bool {
        match message {
            ToHub::Dialled(dial) => self.look.dials.push(dial),
            ToHub::Up {
                conn,
                socket,
                commands,
            } => self.up(conn, socket, commands),
            ToHub::Claim {
                id,
                conn,
                commands,
                reply,
            } => self.claim(&id, conn, commands, &reply),
            ToHub::Gone(conn) => self.gone(conn),
            ToHub::Seen(seen) => self.look.seen.push(seen),
            ToHub::Pair { body, reply } => {
                self.look.pairings.push(body);
                let answer = self.refusal.clone().unwrap_or_else(|| {
                    let ok = json!({ "url": self.link_url, "token": self.token });
                    (200, ok.to_string())
                });
                let _left = reply.try_send(answer);
            }
            ToHub::RefusePairing(status, body) => self.refusal = Some((status, body)),
            ToHub::Tamper(tamper) => self.tamper = tamper,
            ToHub::WaitLinks(n, reply) => {
                self.waiters.push((n, reply));
                self.wake();
            }
            ToHub::Stream(via, reply) => self.stream(via, reply),
            ToHub::Look(reply) => {
                let _left = reply.try_send(self.look.clone());
            }
            ToHub::Silent => self.tell_all(|| Command::Silent, false),
            ToHub::HalfClose => self.tell_all(|| Command::HalfClose, true),
            ToHub::CloseLink(code) => self.tell_all(|| Command::Close(code, String::new()), true),
            ToHub::Stop => return false,
        }
        true
    }

    fn up(&mut self, conn: u64, socket: Socket, commands: SyncSender<Command>) {
        self.conns.insert(conn, commands.clone());
        match socket {
            Socket::Link => {
                self.links.push(Link {
                    conn,
                    commands,
                    open: true,
                });
                self.look.links = self.links.len();
                self.wake();
            }
            Socket::Spare => {
                // One spare a server: a newer one closes the older (1000).
                if let Some((_, older)) = self.spare.replace((conn, commands)) {
                    let _gone = older.try_send(Command::Close(1000, "a newer spare".into()));
                }
            }
        }
    }

    fn claim(
        &mut self,
        id: &str,
        conn: u64,
        commands: SyncSender<Command>,
        reply: &SyncSender<Option<Attached>>,
    ) {
        let Some(pending) = self.pending.remove(id) else {
            let _left = reply.try_send(None);
            return;
        };
        self.conns.insert(conn, commands.clone());
        let parts = StreamParts {
            stream: pending.attached.stream,
            commands,
            from_daemon: pending.from_daemon,
            tamper: pending.attached.tamper.clone(),
        };
        let _left = reply.try_send(Some(pending.attached));
        let _left = pending.reply.try_send(Ok(parts));
    }

    fn gone(&mut self, conn: u64) {
        self.conns.remove(&conn);
        for link in self.links.iter_mut().filter(|link| link.conn == conn) {
            link.open = false;
        }
        if self.spare.as_ref().is_some_and(|(spare, _)| *spare == conn) {
            self.spare = None;
        }
    }

    /// A browser's stream: on the spare when one is held and no link is named, else asked of
    /// the `via`-th link dialled (from 1), or of the newest one open.
    fn stream(&mut self, via: Option<usize>, reply: SyncSender<Result<StreamParts, String>>) {
        self.streams += 1;
        let (browser, from_daemon) = sync_channel(4096);
        let attached = Attached {
            browser,
            tamper: self.tamper.clone(),
            stream: self.streams,
        };
        if via.is_none()
            && let Some((_, commands)) = self.spare.take()
        {
            let parts = StreamParts {
                stream: attached.stream,
                commands: commands.clone(),
                from_daemon,
                tamper: attached.tamper.clone(),
            };
            let attach = commands.try_send(Command::Attach(attached));
            let _left = reply.try_send(
                attach
                    .map(|()| parts)
                    .map_err(|error| format!("the spare is gone: {error}")),
            );
            return;
        }
        let link = match via {
            Some(n) => self.links.get(n.wrapping_sub(1)).filter(|link| link.open),
            None => self.links.iter().rev().find(|link| link.open),
        };
        let Some(link) = link else {
            let _left = reply.try_send(Err(format!("no link up to ask (link {via:?})")));
            return;
        };
        let id = format!("stream-{}", self.streams);
        let open = json!({ "open": id }).to_string();
        if link.commands.try_send(Command::Text(open)).is_err() {
            let _left = reply.try_send(Err("the link is gone".into()));
            return;
        }
        self.pending.insert(
            id,
            Pending {
                attached,
                from_daemon,
                reply,
            },
        );
    }

    /// `command` to every open socket, or to the open links only.
    fn tell_all(&self, command: impl Fn() -> Command, links_only: bool) {
        if links_only {
            for link in self.links.iter().filter(|link| link.open) {
                let _gone = link.commands.try_send(command());
            }
        } else {
            for commands in self.conns.values() {
                let _gone = commands.try_send(command());
            }
        }
    }

    /// Answers every wait the links dialled so far meet.
    fn wake(&mut self) {
        let links = self.links.len();
        self.waiters.retain(|(n, reply)| {
            if *n <= links {
                let _left = reply.try_send(());
                false
            } else {
                true
            }
        });
    }
}

/// A close no frame said: the socket went away (1006).
pub(super) fn lost() -> Received {
    Received::Closed(Closed {
        code: 1006,
        reason: String::new(),
    })
}

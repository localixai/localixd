//! A browser's side of a link stream, as the web speaks it (site/content/docs/link.md, "End to end"): `XXpsk3`
//! under a pairing code, pinning the daemon's static key once its first frame opens, `IK` to that
//! key with `initialize` in message 1, then ACP sealed one message a frame.
//! Every message it opens is checked against the ACP v2 schema and kept for the trace.

use localixd_conformance::relay::acp_v2_mismatches;
use localixd_conformance::{Closed, Direction, Failure, Received, StreamEnd};
use localixd_e2e::ik::IkInitiator;
use localixd_e2e::wire::Header;
use localixd_e2e::xx::XxInitiator;
use localixd_e2e::{
    E2eError, FrameChannel, FrameOptions, KeyPair, Nameplate, PairingCode, Psk, PublicKey, Start,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long a browser waits for the daemon's next frame.
pub(crate) const WITHIN: Duration = Duration::from_secs(20);

fn e2e(error: &E2eError) -> Failure {
    Failure(format!("e2e: {error}"))
}

/// The browser's `initialize`, id 0, as every stream begins: it advertises the extension, as
/// the service's web does, to be told of sessions and the rest (`ai.localix/protocol`).
fn initialize() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": 2,
            "info": { "name": "localixd-conformance-browser", "version": "0" },
            "capabilities": { "_meta": localixd_contracts::meta::advertisement() },
        },
    })
}

/// One browser: its own key, and the daemon's once a pairing proved it.
pub(crate) struct Browser {
    keys: KeyPair,
    pub(crate) pinned: Option<PublicKey>,
}

/// How an open or a pairing went.
pub(crate) enum Attempt {
    /// `initialize` answered: the stream is served.
    Served(Box<Session>),
    /// The daemon closed the stream first.
    Closed(Closed),
}

impl Attempt {
    pub(crate) fn served(self) -> Result<Session, Failure> {
        match self {
            Self::Served(session) => Ok(*session),
            Self::Closed(closed) => Err(Failure(format!("closed, not served: {closed:?}"))),
        }
    }

    pub(crate) fn closed(self) -> Result<Closed, Failure> {
        match self {
            Self::Closed(closed) => Ok(closed),
            Self::Served(session) => Err(Failure(format!(
                "served, not closed: {}",
                session.initialized
            ))),
        }
    }
}

/// The daemon's next frame, or its close.
fn next(stream: &mut StreamEnd) -> Result<Result<Vec<u8>, Closed>, Failure> {
    Ok(match stream.next(WITHIN)? {
        Received::Frame(frame) => Ok(frame),
        Received::Closed(closed) => Err(closed),
    })
}

impl Browser {
    pub(crate) fn new() -> Result<Self, Failure> {
        Ok(Self {
            keys: KeyPair::generate().map_err(|error| e2e(&error))?,
            pinned: None,
        })
    }

    /// Pairs under `code`; pins the daemon's key once its answer to `initialize` opens.
    pub(crate) fn pair(
        &mut self,
        stream: StreamEnd,
        code: &PairingCode,
    ) -> Result<Attempt, Failure> {
        let keys = code.keys();
        self.pair_with(stream, keys.nameplate, &keys.psk)
    }

    /// Pairs under a nameplate and a pre-shared key that need not be the code's.
    pub(crate) fn pair_with(
        &mut self,
        mut stream: StreamEnd,
        nameplate: Nameplate,
        psk: &Psk,
    ) -> Result<Attempt, Failure> {
        let header = Header::Pair(nameplate);
        let prologue = header.prologue();
        let (awaiting, first) = XxInitiator::new(Start::new(&self.keys, &prologue), psk)
            .and_then(|start| start.write_first(&[]))
            .map_err(|error| e2e(&error))?;
        stream.send(&header.frame(&first));
        let second = match next(&mut stream)? {
            Ok(frame) => frame,
            Err(closed) => return Ok(Attempt::Closed(closed)),
        };
        let (confirming, _empty) = awaiting.read_second(&second).map_err(|error| e2e(&error))?;
        let daemon = confirming.remote_static().map_err(|error| e2e(&error))?;
        let name = json!({ "name": "Test browser" }).to_string();
        let (session, third) = confirming
            .write_third(name.as_bytes())
            .map_err(|error| e2e(&error))?;
        stream.send(&third);
        let mut session = Session::new(stream, session.into_channel(FrameOptions::default()));
        session.send(&initialize())?;
        match session.answer(0)? {
            Ok(answer) => {
                session.initialized = answer;
                self.pinned = Some(daemon);
                Ok(Attempt::Served(Box::new(session)))
            }
            Err(closed) => Ok(Attempt::Closed(closed)),
        }
    }

    /// Opens with `IK` to the key this browser pinned.
    pub(crate) fn open(&self, stream: StreamEnd) -> Result<Attempt, Failure> {
        let pinned = self
            .pinned
            .ok_or_else(|| Failure("no daemon key pinned yet".into()))?;
        self.open_pinned(stream, &pinned)
    }

    /// Opens with `IK` to `pinned`, whatever the browser pinned.
    pub(crate) fn open_pinned(
        &self,
        mut stream: StreamEnd,
        pinned: &PublicKey,
    ) -> Result<Attempt, Failure> {
        let header = Header::Open;
        let prologue = header.prologue();
        let first = initialize();
        let (awaiting, message) = IkInitiator::new(Start::new(&self.keys, &prologue), pinned)
            .and_then(|start| start.write_first(first.to_string().as_bytes()))
            .map_err(|error| e2e(&error))?;
        stream.send(&header.frame(&message));
        let answer = match next(&mut stream)? {
            Ok(frame) => frame,
            Err(closed) => return Ok(Attempt::Closed(closed)),
        };
        let (session, _empty) = awaiting.read_answer(&answer).map_err(|error| e2e(&error))?;
        let mut session = Session::new(stream, session.into_channel(FrameOptions::default()));
        session.asked(&first);
        match session.answer(0)? {
            Ok(answer) => {
                session.initialized = answer;
                Ok(Attempt::Served(Box::new(session)))
            }
            Err(closed) => Ok(Attempt::Closed(closed)),
        }
    }
}

/// A served stream: sealed ACP both ways.
pub(crate) struct Session {
    pub(crate) stream: StreamEnd,
    channel: FrameChannel,
    /// Every message both ways, opened, in order.
    pub(crate) messages: Vec<(Direction, Value)>,
    /// Methods by the ids they were asked under, to check each answer by its method's type.
    methods: BTreeMap<u64, String>,
    next_id: u64,
    pub(crate) initialized: Value,
}

impl Session {
    fn new(stream: StreamEnd, channel: FrameChannel) -> Self {
        Self {
            stream,
            channel,
            messages: Vec::new(),
            methods: BTreeMap::new(),
            next_id: 1,
            initialized: Value::Null,
        }
    }

    /// The device `initialize` named: `_meta["ai.localix/daemon"].access.device`.
    pub(crate) fn device(&self) -> Option<String> {
        self.initialized["result"]["_meta"]["ai.localix/daemon"]["access"]["device"]
            .as_str()
            .map(str::to_owned)
    }

    /// Keeps a request this browser sent, as the trace has it.
    fn asked(&mut self, message: &Value) {
        if let (Some(id), Some(method)) = (message["id"].as_u64(), message["method"].as_str()) {
            self.methods.insert(id, method.into());
        }
        self.messages.push((Direction::ToDaemon, message.clone()));
    }

    fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let frame = self
            .channel
            .seal(message.to_string().as_bytes())
            .map_err(|error| e2e(&error))?;
        self.stream.send(&frame);
        self.asked(message);
        Ok(())
    }

    /// A request; its whole answer, or how the stream closed before it.
    pub(crate) fn try_request(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<Result<Value, Closed>, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        self.answer(id)
    }

    /// A request that must be answered.
    pub(crate) fn request(&mut self, method: &str, params: &Value) -> Result<Value, Failure> {
        self.try_request(method, params)?
            .map_err(|closed| Failure(format!("{method}: the stream closed: {closed:?}")))
    }

    /// Opens frames until the answer to `id`, or the close.
    fn answer(&mut self, id: u64) -> Result<Result<Value, Closed>, Failure> {
        loop {
            match self.heard()? {
                Ok(message) => {
                    if message["id"].as_u64() == Some(id) && message.get("method").is_none() {
                        return Ok(Ok(message));
                    }
                }
                Err(closed) => return Ok(Err(closed)),
            }
        }
    }

    /// Opens frames until the stream closes; how it closed.
    pub(crate) fn closed(&mut self) -> Result<Closed, Failure> {
        loop {
            if let Err(closed) = self.heard()? {
                return Ok(closed);
            }
        }
    }

    /// The next message, opened, checked and kept; or the close.
    fn heard(&mut self) -> Result<Result<Value, Closed>, Failure> {
        let frame = match next(&mut self.stream)? {
            Ok(frame) => frame,
            Err(closed) => return Ok(Err(closed)),
        };
        let body = self
            .channel
            .open(frame)
            .map_err(|error| e2e(&error))?
            .into_vec();
        let message: Value = serde_json::from_slice(&body)
            .map_err(|error| Failure(format!("a sealed frame is not JSON: {error}")))?;
        let answering = message["id"]
            .as_u64()
            .filter(|_| message.get("method").is_none())
            .and_then(|id| self.methods.get(&id))
            .map(String::as_str);
        let mismatches = acp_v2_mismatches(&message, answering);
        if !mismatches.is_empty() {
            return Err(Failure(format!(
                "not ACP v2: {message}\n  {}",
                mismatches.join("\n  ")
            )));
        }
        self.messages.push((Direction::FromDaemon, message.clone()));
        Ok(Ok(message))
    }

    /// Every message the daemon sent, opened.
    pub(crate) fn daemon_messages(&self) -> impl Iterator<Item = &Value> {
        self.messages
            .iter()
            .filter(|(direction, _)| *direction == Direction::FromDaemon)
            .map(|(_, message)| message)
    }
}

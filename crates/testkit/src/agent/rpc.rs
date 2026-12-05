//! JSON-RPC 2.0 over newline-delimited JSON, as the TypeScript ACP SDK (2.9.1) speaks it on an
//! agent's side: requests answered concurrently, each with its own cancel (`$/cancel_request`),
//! requests of its own to the client that send `$/cancel_request` when their turn is cancelled
//! and go on waiting for the answer, and v2's guard (`initialize` first, request ids strings or
//! integers). Messages are written in the order they are sent, one task writing them all.

use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use super::abort::Abort;
use super::error::RpcError;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// How many messages may wait for the writer before a sender waits (S6).
const OUTBOX: usize = 1024;

/// A request's answer, and work to start once the answer is on its way (a prompt's turn).
pub(super) struct Reply {
    /// The result.
    pub(super) result: Value,
    /// Started after the answer was queued, so what it sends follows the answer.
    pub(super) then: Option<Pin<Box<dyn Future<Output = ()>>>>,
}

impl From<Value> for Reply {
    fn from(result: Value) -> Self {
        Self { result, then: None }
    }
}

/// What answers a request: its method, params, cancel and id (a question tied to it names it).
pub(super) type Requests = Rc<
    dyn Fn(String, Value, Abort, Value) -> Pin<Box<dyn Future<Output = Result<Reply, RpcError>>>>,
>;
/// What hears a notification.
pub(super) type Notifications = Rc<dyn Fn(&str, &Value)>;

/// The agent's side of the connection: what it sends and the requests it waits on.
#[derive(Debug)]
pub(super) struct Peer {
    out: mpsc::Sender<Value>,
    pending: RefCell<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>,
    next: Cell<u64>,
    closed: Abort,
}

impl Peer {
    /// A peer whose messages the returned receiver gets, in order.
    #[must_use]
    pub(super) fn new() -> (Rc<Self>, mpsc::Receiver<Value>) {
        let (out, outbox) = mpsc::channel(OUTBOX);
        let peer = Self {
            out,
            pending: RefCell::default(),
            next: Cell::new(0),
            closed: Abort::default(),
        };
        (Rc::new(peer), outbox)
    }

    /// Raised when the connection ended.
    #[must_use]
    pub(super) fn closed(&self) -> &Abort {
        &self.closed
    }

    /// Sends a notification.
    ///
    /// # Errors
    /// The closed connection's error.
    pub(super) async fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.write(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }

    /// Sends a request and waits for its answer. When `cancel` is raised meanwhile (and was not
    /// before), `$/cancel_request` is sent and the answer still awaited, as the SDK does.
    ///
    /// # Errors
    /// The client's error answer, or the closed connection's error.
    pub(super) async fn request(
        &self,
        method: &str,
        params: Value,
        cancel: &Abort,
    ) -> Result<Value, RpcError> {
        let id = self.next.get();
        self.next.set(id.saturating_add(1));
        let (answered, mut answer) = oneshot::channel();
        self.pending.borrow_mut().insert(id, answered);
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(request).await?;
        if !cancel.aborted() {
            tokio::select! {
                biased;
                came = &mut answer => return came.unwrap_or_else(|_| Err(RpcError::closed())),
                () = cancel.wait() => {}
            }
            // A failed cancel is the closed connection, which the answer reports too.
            let _sent = self
                .notify("$/cancel_request", json!({ "requestId": id }))
                .await;
        }
        answer.await.unwrap_or_else(|_| Err(RpcError::closed()))
    }

    async fn write(&self, message: Value) -> Result<(), RpcError> {
        if self.closed.aborted() {
            return Err(RpcError::closed());
        }
        self.out
            .send(message)
            .await
            .map_err(|_closed| RpcError::closed())
    }

    /// Ends the connection: what waits on an answer gets the closed connection's error.
    fn close(&self) {
        self.closed.abort();
        self.pending.borrow_mut().clear();
    }

    fn answered(&self, message: &Value) {
        let Some(id) = message["id"].as_u64() else {
            return;
        };
        let Some(waiting) = self.pending.borrow_mut().remove(&id) else {
            return;
        };
        let answer = match message.get("error") {
            Some(error) => Err(RpcError::new(
                error["code"].as_i64().unwrap_or(-32603),
                error["message"].as_str().unwrap_or_default(),
                error.get("data").cloned(),
            )),
            None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        // A request nobody waits on any more drops its answer, as the SDK does.
        let _nobody = waiting.send(answer);
    }
}

/// The most bytes of lines written in one go; past it the rest waits for the next write.
const MOST_BATCHED: usize = 1 << 20;

/// Writes every message the peer sends, one line each, until the outbox closes or a write fails;
/// then the connection is closed. The lines already waiting go out in one write, flushed once the
/// outbox is empty: a flush per line costs a hop to tokio's blocking pool each, and a replay of a
/// long history made the bench measure this agent instead of the daemon. Order is kept, and the
/// last line waiting is never held back.
pub(super) async fn write_all(
    peer: Rc<Peer>,
    mut outbox: mpsc::Receiver<Value>,
    mut out: impl AsyncWrite + Unpin,
) {
    let mut batch = String::new();
    while let Some(message) = outbox.recv().await {
        batch.clear();
        push_line(&mut batch, &message);
        while batch.len() < MOST_BATCHED {
            let Ok(more) = outbox.try_recv() else {
                break;
            };
            push_line(&mut batch, &more);
        }
        if out.write_all(batch.as_bytes()).await.is_err() || out.flush().await.is_err() {
            break;
        }
    }
    peer.close();
}

/// Adds `message` to `batch` as one line.
fn push_line(batch: &mut String, message: &Value) {
    batch.push_str(&message.to_string());
    batch.push('\n');
}

/// Where a connection stands on `initialize` (v2: nothing else is served before it).
#[derive(Debug, Default)]
struct Guard {
    initialized: Cell<bool>,
    other_seen: Cell<bool>,
}

impl Guard {
    /// Why a request may not be served now, if it may not.
    fn refuses(&self, method: &str) -> Option<RpcError> {
        if method == "initialize" {
            if self.initialized.get() && self.other_seen.get() {
                let why = json!("ACP v2 initialize must not be repeated after other requests");
                return Some(RpcError::invalid_request(Some(why), None));
            }
            // The version is the lane's to judge: a v2 agent refuses an older one, a v1 agent
            // answers 1 to any (`handlers`, `v1`).
            return None;
        }
        if !self.initialized.get() {
            let why = format!("ACP v2 connection must be initialized before '{method}'");
            return Some(RpcError::invalid_request(Some(json!(why)), None));
        }
        self.other_seen.set(true);
        None
    }
}

/// `-32022` for a version under v2, `-32602` for none; a later one is served as v2.
pub(super) fn version_refused(params: &Value) -> Option<RpcError> {
    let Some(requested) = params["protocolVersion"].as_u64() else {
        return Some(RpcError::invalid_params(
            json!({ "protocolVersion": params["protocolVersion"] }),
        ));
    };
    (requested < 2).then(|| {
        let data = json!({ "requested": requested, "supported": [2] });
        RpcError::new(-32022, "Unsupported protocol version", Some(data))
    })
}

/// Reads messages until the input ends, answering requests with `requests` and handing
/// notifications to `notifications`; one message is dispatched before the next is read.
pub(super) async fn serve(
    peer: Rc<Peer>,
    input: impl AsyncBufRead + Unpin,
    requests: Requests,
    notifications: Notifications,
) {
    let guard = Rc::new(Guard::default());
    let incoming: Rc<RefCell<BTreeMap<String, Abort>>> = Rc::default();
    let mut lines = input.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match (
            message.get("method").and_then(Value::as_str),
            message.get("id"),
        ) {
            (Some(method), Some(id)) => {
                let call = Call {
                    peer: Rc::clone(&peer),
                    guard: Rc::clone(&guard),
                    incoming: Rc::clone(&incoming),
                    id: id.clone(),
                };
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                let answer = call.answer(method.to_owned(), params, Rc::clone(&requests));
                tokio::task::spawn_local(answer);
            }
            (Some("$/cancel_request"), None) => {
                let id = message["params"]["requestId"].to_string();
                if let Some(cancel) = incoming.borrow().get(&id) {
                    cancel.abort();
                }
            }
            (Some(method), None) if guard.initialized.get() => {
                notifications(method, &message["params"]);
            }
            (None, Some(_)) => peer.answered(&message),
            (_, None) => {}
        }
        tokio::task::yield_now().await;
    }
    for cancel in incoming.borrow().values() {
        cancel.abort();
    }
    peer.close();
}

/// One incoming request on its way to an answer.
struct Call {
    peer: Rc<Peer>,
    guard: Rc<Guard>,
    incoming: Rc<RefCell<BTreeMap<String, Abort>>>,
    id: Value,
}

impl Call {
    async fn answer(self, method: String, params: Value, requests: Requests) {
        let valid_id = self.id.is_string() || self.id.is_i64() || self.id.is_u64();
        let reply = if valid_id {
            self.served(method, params, &requests).await
        } else {
            let why = "ACP v2 request IDs must be strings or integers";
            Err(RpcError::invalid_request(None, Some(why)))
        };
        let id = if valid_id { self.id } else { Value::Null };
        let (answer, then) = match reply {
            Ok(reply) => (
                json!({ "jsonrpc": "2.0", "id": id, "result": reply.result }),
                reply.then,
            ),
            Err(error) => (
                json!({ "jsonrpc": "2.0", "id": id, "error": error.to_json() }),
                None,
            ),
        };
        // An answer on a closed connection goes nowhere, as the SDK's does.
        if self.peer.write(answer).await.is_ok()
            && let Some(then) = then
        {
            tokio::task::spawn_local(then);
        }
    }

    async fn served(
        &self,
        method: String,
        params: Value,
        requests: &Requests,
    ) -> Result<Reply, RpcError> {
        if let Some(refused) = self.guard.refuses(&method) {
            return Err(refused);
        }
        let key = self.id.to_string();
        let cancel = Abort::default();
        self.incoming
            .borrow_mut()
            .insert(key.clone(), cancel.clone());
        let initialize = method == "initialize";
        let reply = requests(method, params, cancel, self.id.clone()).await;
        self.incoming.borrow_mut().remove(&key);
        if initialize && reply.is_ok() {
            self.guard.initialized.set(true);
        }
        reply
    }
}

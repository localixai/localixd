//! A harness's connection, driven as the SDK's raw client: the core's frames go out through the
//! SDK and whatever the harness sends is handed to the shell as frames, the envelope taken off.
//! The connection is version-neutral (the SDK's `Builder::new`, "for protocol-routing
//! infrastructure that validates `initialize` itself"): the answer to `initialize` is handed over
//! as it came, and the shell reads which version the harness picked and speaks it (D3).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_client_protocol::{
    Agent, Builder, Client, ConnectionTo, Dispatch, Lines, RawJsonRpcId, Responder, UntypedMessage,
};
use futures::{Sink, Stream};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToHarness};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::ids;
use crate::outbox::{Inbox, Msg, Outbox};
use crate::owed::Kind;
use crate::{AcpError, Deliver};

/// Drives one harness's connection until its output ends or the shell closes it, then delivers
/// [`Inbound::Closed`].
///
/// # Errors
/// [`AcpError::Connection`] when the SDK ends the connection with an error.
pub async fn drive_harness<O, I, D>(
    lines: Lines<O, I>,
    deliver: D,
    outbox: Outbox<ToHarness>,
    inbox: Inbox<ToHarness>,
) -> Result<(), AcpError>
where
    O: Sink<String, Error = std::io::Error> + Send + 'static,
    I: Stream<Item = std::io::Result<String>> + Send + 'static,
    D: Deliver,
{
    let numbers = Arc::new(AtomicU64::new(1));
    let handed = deliver.clone();
    let keeper = outbox.clone();
    let closing = deliver.clone();
    let driven = Builder::new(Client)
        .name("localixd")
        .on_receive_dispatch(
            async move |dispatch: Dispatch, _connection: ConnectionTo<Agent>| {
                match dispatch {
                    Dispatch::Request(UntypedMessage { method, mut params }, responder) => {
                        let req = ReqId::new(numbers.fetch_add(1, Ordering::Relaxed));
                        if let Some(named) = ids::named_by_harness(&method, &params) {
                            ids::for_core(&mut params, lookup(&keeper, named).await);
                        }
                        if keeper
                            .keep(Msg::Keep(req, Box::new(responder), Kind::Other))
                            .await
                        {
                            handed
                                .deliver(Inbound::Request {
                                    req,
                                    method,
                                    params,
                                })
                                .await;
                        }
                    }
                    Dispatch::Notification(UntypedMessage { method, params }) => {
                        handed
                            .deliver(Inbound::Notification { method, params })
                            .await;
                    }
                    Dispatch::Response(result, router) => router.route_with_result(result)?,
                }
                Ok(())
            },
            agent_client_protocol::on_receive_dispatch!(),
        )
        .connect_with(lines, async move |connection: ConnectionTo<Agent>| {
            run(&connection, inbox, &outbox, &deliver).await;
            Ok(())
        })
        .await;
    closing.deliver(Inbound::Closed).await;
    driven.map_err(AcpError::Connection)
}

async fn run<D: Deliver>(
    connection: &ConnectionTo<Agent>,
    mut inbox: Inbox<ToHarness>,
    outbox: &Outbox<ToHarness>,
    deliver: &D,
) {
    let mut kept: BTreeMap<ReqId, Box<Responder<Value>>> = BTreeMap::new();
    // The wire id of each request of the core's in flight, for a question tied to one (`ids`).
    let mut sent: BTreeMap<AskId, RawJsonRpcId> = BTreeMap::new();
    loop {
        let msg = tokio::select! {
            biased;
            msg = inbox.0.recv() => msg,
            () = connection.incoming_closed() => None,
        };
        let alive = match msg {
            None | Some(Msg::Close) => false,
            Some(Msg::Keep(req, responder, _)) => {
                kept.insert(req, responder);
                true
            }
            Some(Msg::Settled(ask)) => {
                sent.remove(&ask);
                true
            }
            Some(Msg::Lookup(named, answer)) => {
                let ask = (sent.iter()).find_map(|(ask, id)| (*id == named).then_some(*ask));
                // The asker may be gone: nothing is to be told then.
                let _gone = answer.send(ask);
                true
            }
            Some(Msg::Frame(frame)) => match frame {
                ToHarness::Initialize { ask, request } => match serde_json::to_value(&*request) {
                    Ok(params) => {
                        let out = (ask, "initialize", params);
                        send(connection, (outbox, deliver), &mut sent, out).await
                    }
                    Err(error) => {
                        let error = Error::internal_error().data(error.to_string());
                        let result = Err(error);
                        deliver.deliver(Inbound::Answer { ask, result }).await
                    }
                },
                ToHarness::Request {
                    ask,
                    method,
                    params,
                } => {
                    send(
                        connection,
                        (outbox, deliver),
                        &mut sent,
                        (ask, method, params),
                    )
                    .await
                }
                ToHarness::Notify { method, params } => UntypedMessage::new(method, params)
                    .and_then(|message| connection.send_notification(message))
                    .is_ok(),
                ToHarness::Answer { req, result } => kept.remove(&req).is_none_or(|responder| {
                    responder
                        .respond_with_result(result.map_err(Into::into))
                        .is_ok()
                }),
            },
        };
        if !alive {
            return;
        }
    }
}

/// The core's number for the request of its that the harness knows by `named`, asked of the
/// connection's task, which alone keeps the wire ids (one order, no lock, P2); none when the
/// core has none in flight under it or the task is gone.
async fn lookup(keeper: &Outbox<ToHarness>, named: RawJsonRpcId) -> Option<AskId> {
    let (answer, answered) = oneshot::channel();
    if !keeper.keep(Msg::Lookup(named, answer)).await {
        return None;
    }
    answered.await.ok().flatten()
}

/// Sends the harness a request of the core's, keeping its wire id in `sent` until it settles;
/// its answer is delivered as [`Inbound::Answer`], as it came (an `initialize` answer too: the
/// shell reads the version in it). `false` when the connection or the shell is gone.
async fn send<D: Deliver>(
    connection: &ConnectionTo<Agent>,
    (outbox, deliver): (&Outbox<ToHarness>, &D),
    sent: &mut BTreeMap<AskId, RawJsonRpcId>,
    (ask, method, params): (AskId, &str, Value),
) -> bool {
    match UntypedMessage::new(method, params) {
        Ok(message) => {
            let answer = answered(outbox, deliver, ask);
            let request = connection.send_request(message);
            sent.insert(ask, request.id().clone());
            request
                .on_receiving_result(move |result| answer(result.map(Ok)))
                .is_ok()
        }
        Err(error) => {
            deliver
                .deliver(Inbound::Answer {
                    ask,
                    result: Err(error.into()),
                })
                .await
        }
    }
}

/// What the SDK gives a callback for one request: its result, or the SDK's error.
type Outcome = Result<Result<Value, Error>, agent_client_protocol::Error>;

/// What a callback hands back to the SDK once the answer is delivered.
type Delivered = futures::future::BoxFuture<'static, Result<(), agent_client_protocol::Error>>;

/// The callback that delivers a harness's answer to the core's request `ask`.
fn answered<D: Deliver>(
    outbox: &Outbox<ToHarness>,
    deliver: &D,
    ask: AskId,
) -> impl FnOnce(Outcome) -> Delivered + Send + 'static {
    let (deliver, settled) = (deliver.clone(), outbox.clone());
    move |result| {
        Box::pin(async move {
            settled.keep(Msg::Settled(ask)).await;
            let result = result.map_err(Error::from).and_then(|inner| inner);
            deliver.deliver(Inbound::Answer { ask, result }).await;
            Ok(())
        })
    }
}

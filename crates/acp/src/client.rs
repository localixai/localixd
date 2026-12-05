//! A client's connection, served as the SDK's raw agent: whatever the client sends is handed to
//! the shell as frames, and the core's frames go out through the SDK. The connection is
//! version-neutral (the SDK's `Builder::new`, "for protocol-routing infrastructure that validates
//! `initialize` itself"): the shell reads the version the client's `initialize` asks and speaks
//! the one it selects (D3).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_client_protocol::{
    Agent, Builder, Client, ConnectionTo, Dispatch, Lines, UntypedMessage,
};
use futures::{Sink, Stream};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToClient};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::ids;
use crate::outbox::{Inbox, Msg, Outbox};
use crate::owed::{Kind, Owed};
use crate::{AcpError, Deliver};

/// Serves one client's connection until it closes or the shell closes it, then delivers
/// [`Inbound::Closed`]. `outbox` and `inbox` are the two halves of the connection's
/// [`outbox`](crate::outbox()).
///
/// The client's input ending is not the connection's end (ACP's stdio transport, "Shutdown": the
/// agent exits once it has finished or stopped its work; D3: no request is dropped unanswered).
/// Every request read before it is still answered; once only turns wait (`session/prompt` as v1
/// has it, D6), `quiet` is told, so the shell decides what a turn in flight does; the connection
/// ends when nothing waits or the shell closes it.
///
/// # Errors
/// [`AcpError::Connection`] when the SDK ends the connection with an error (the transport
/// failed).
pub async fn serve_client<O, I, D>(
    lines: Lines<O, I>,
    deliver: D,
    outbox: Outbox<ToClient>,
    inbox: Inbox<ToClient>,
    quiet: oneshot::Sender<()>,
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
    let served = Builder::new(Agent)
        .name("localixd")
        .on_receive_dispatch(
            async move |dispatch: Dispatch, _connection: ConnectionTo<Client>| {
                match dispatch {
                    Dispatch::Request(UntypedMessage { method, params }, responder) => {
                        let req = ReqId::new(numbers.fetch_add(1, Ordering::Relaxed));
                        let kept = Msg::Keep(req, Box::new(responder), Kind::of(&method));
                        if keeper.keep(kept).await {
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
        .connect_with(lines, async move |connection: ConnectionTo<Client>| {
            run(&connection, (inbox, quiet), &outbox, &deliver).await;
            Ok(())
        })
        .await;
    closing.deliver(Inbound::Closed).await;
    served.map_err(AcpError::Connection)
}

/// The connection's task: takes the outbox in order until the shell closes it, the client cannot
/// be written to, or the client's input has ended and no request of its waits.
async fn run<D: Deliver>(
    connection: &ConnectionTo<Client>,
    (mut inbox, quiet): (Inbox<ToClient>, oneshot::Sender<()>),
    outbox: &Outbox<ToClient>,
    deliver: &D,
) {
    let mut owed = Owed::default();
    let mut sent = BTreeMap::new();
    let (mut input_ended, mut quiet) = (false, Some(quiet));
    loop {
        if input_ended {
            if owed.only_turns()
                && let Some(quiet) = quiet.take()
            {
                // The shell may be gone already; then nothing is to be decided.
                let _gone = quiet.send(());
            }
            if owed.is_empty() {
                return;
            }
        }
        // Every request read before the input ended was kept before the SDK says it ended: the
        // SDK hands requests over in order and the handler keeps each before it returns.
        let msg = tokio::select! {
            biased;
            msg = inbox.0.recv() => msg,
            () = connection.incoming_closed(), if !input_ended => {
                input_ended = true;
                continue;
            }
        };
        match msg {
            None | Some(Msg::Close) => return,
            Some(Msg::Keep(req, responder, kind)) => {
                owed.keep(req, responder, kind);
            }
            Some(Msg::Settled(ask)) => {
                sent.remove(&ask);
            }
            // A client's requests are never looked up: only a harness names the core's.
            Some(Msg::Lookup(_, answer)) => {
                let _gone = answer.send(None);
            }
            Some(Msg::Frame(frame)) => {
                let alive = match frame {
                    ToClient::Answer { req, result } => {
                        owed.take(req, &result).is_none_or(|responder| {
                            responder
                                .respond_with_result(result.map_err(Into::into))
                                .is_ok()
                        })
                    }
                    ToClient::Notify { method, params } => UntypedMessage::new(method, params)
                        .and_then(|message| connection.send_notification(message))
                        .is_ok(),
                    ToClient::Ask {
                        ask,
                        method,
                        mut params,
                    } => {
                        let asked = match tied(&owed, method, &mut params) {
                            Ok(()) => {
                                ask_client(connection, outbox, deliver, ask, method, params).await
                            }
                            Err(error) => failed(deliver, ask, error).await,
                        };
                        match asked {
                            Asked::Sent(handle) => {
                                sent.insert(ask, handle);
                                true
                            }
                            Asked::Failed => true,
                            Asked::Gone => false,
                        }
                    }
                    ToClient::Withdraw(ask) => sent.remove(&ask).is_none_or(
                        |handle: agent_client_protocol::RequestCancellationHandle| {
                            handle.cancel().is_ok()
                        },
                    ),
                };
                if !alive {
                    return;
                }
            }
        }
    }
}

/// How sending a request of the core's went.
enum Asked {
    /// It is out; its cancellation, kept until it settles.
    Sent(agent_client_protocol::RequestCancellationHandle),
    /// It could not be sent; the core was answered with the error.
    Failed,
    /// The shell is gone.
    Gone,
}

/// A question tied to one of the client's calls (`ids`) names it by the client's own id; a call
/// no longer owed (answered meanwhile) cannot be named, and the question is failed.
fn tied(owed: &Owed, method: &str, params: &mut Value) -> Result<(), Error> {
    let Some(req) = ids::named_by_core(method, params) else {
        return Ok(());
    };
    let id = owed.wire_id(req).ok_or_else(|| {
        Error::invalid_params().data("the call this question is tied to was answered")
    })?;
    ids::for_client(params, &id);
    Ok(())
}

/// The core's request `ask` answered with `error` before it went out.
async fn failed<D: Deliver>(deliver: &D, ask: AskId, error: Error) -> Asked {
    let result = Err(error);
    if deliver.deliver(Inbound::Answer { ask, result }).await {
        Asked::Failed
    } else {
        Asked::Gone
    }
}

/// Sends the client a request of the core's; its answer is delivered as [`Inbound::Answer`].
async fn ask_client<D: Deliver>(
    connection: &ConnectionTo<Client>,
    outbox: &Outbox<ToClient>,
    deliver: &D,
    ask: AskId,
    method: &'static str,
    params: Value,
) -> Asked {
    let message = match UntypedMessage::new(method, params) {
        Ok(message) => message,
        Err(error) => return failed(deliver, ask, error.into()).await,
    };
    let request = connection.send_request(message);
    let handle = request.cancellation_handle();
    let (deliver, settled) = (deliver.clone(), outbox.clone());
    let registered = request.on_receiving_result(move |result| async move {
        settled.keep(Msg::Settled(ask)).await;
        deliver
            .deliver(Inbound::Answer {
                ask,
                result: result.map_err(Into::into),
            })
            .await;
        Ok(())
    });
    if registered.is_ok() {
        Asked::Sent(handle)
    } else {
        Asked::Gone
    }
}

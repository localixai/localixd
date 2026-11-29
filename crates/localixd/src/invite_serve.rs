//! Hands a browser invite to the `serve` of this home over its Unix socket: holding the socket is
//! being the device `local`, which manages devices, so the pre-shared key never touches the disk.
//! ACP v2 `initialize`, then `_ai.localix/devices/invite`; until when the invite is held.

use std::path::Path;
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_contracts::ext::devices::{DevicesInviteParams, DevicesInviteResult};
use localixd_contracts::time::Timestamp;
use localixd_transport::{CLIENT_MESSAGE_BYTES, LineSink, LineStream, Socket};
use serde_json::{Value, json};

const METHOD: &str = "_ai.localix/devices/invite";

/// How long the socket may take to answer before no `serve` is taken to run.
const CONNECT: Duration = Duration::from_secs(5);

/// Hands `invite` to the running `serve` of `home`; when it runs out. None when no `serve`
/// answers on the socket.
///
/// # Errors
/// In words, when a `serve` answers and refuses, or the exchange breaks.
pub async fn invite_serve(
    home: &Path,
    invite: &DevicesInviteParams,
) -> Result<Option<Timestamp>, String> {
    let socket = home.join("daemon.sock");
    let connected = tokio::time::timeout(CONNECT, Socket::connect(&socket, CLIENT_MESSAGE_BYTES));
    let Ok(Ok((mut sink, mut stream))) = connected.await else {
        return Ok(None);
    };
    let exchanged = exchange(&mut sink, &mut stream, invite).await;
    drop(sink.close().await);
    exchanged
        .map(Some)
        .map_err(|said| format!("the running localixd refused the invite: {said}"))
}

/// `initialize`, then the invite; its `until`.
async fn exchange(
    sink: &mut LineSink,
    stream: &mut LineStream,
    invite: &DevicesInviteParams,
) -> Result<Timestamp, String> {
    let hello = json!({
        "protocolVersion": 2,
        "info": { "name": "localixd", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": {},
    });
    request(sink, stream, 1, "initialize", hello).await?;
    let params = serde_json::to_value(invite).map_err(|error| error.to_string())?;
    let result = request(sink, stream, 2, METHOD, params).await?;
    let held: DevicesInviteResult = serde_json::from_value(result)
        .map_err(|_unlike| "the running localixd did not take the invite".to_owned())?;
    Ok(held.until)
}

/// Sends one request and reads lines until its answer: the result, or the error's message.
async fn request(
    sink: &mut LineSink,
    stream: &mut LineStream,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let frame = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    sink.send(frame.to_string())
        .await
        .map_err(|error| error.to_string())?;
    while let Some(line) = stream.next().await {
        let line = line.map_err(|error| error.to_string())?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // A notification or a request of the daemon's is not this answer.
        if message.get("method").is_some() || message.get("id") != Some(&json!(id)) {
            continue;
        }
        if let Some(error) = message.get("error") {
            let said = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("an error");
            return Err(said.to_owned());
        }
        return Ok(message.get("result").cloned().unwrap_or(Value::Null));
    }
    Err("the connection closed before the answer".to_owned())
}

//! `localixd acp` with a `serve` running: this process's stdio carried to it, line for frame, byte
//! for byte. The client's input ending is not the end (ACP's stdio transport, "Shutdown": the
//! agent exits once it has finished or stopped its work; D3: no request is dropped unanswered):
//! what `serve` answers to the requests carried before it still reaches the client, and then the
//! bridge exits. A turn's end is not waited for (an ACP v1 client's `session/prompt`, answered
//! when its turn ends): `serve` goes on with the turn for whoever watches (D6). The bridge ends its
//! side with a WebSocket close and waits, within a bound (S6), for `serve`'s answer to it, so a
//! client leaving reads as a normal close there and only a connection really cut is a failure.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_transport::{LineSink, LineStream};
use serde::Deserialize;
use serde_json::Value;

/// How long the bridge waits for `serve` to answer its close: a daemon that does not answer cannot
/// hold a client's exit.
const CLOSE_WITHIN: Duration = Duration::from_secs(5);

/// What the bridge reads of a line: whether it is a request or an answer, and to what.
#[derive(Deserialize)]
struct Envelope<'a> {
    id: Option<Value>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
}

/// An `initialize` answer, read again for the version `serve` chose (D3).
#[derive(Deserialize)]
struct Initialized {
    result: Chosen,
}

/// The one field of an `initialize` result the bridge reads.
#[derive(Deserialize)]
struct Chosen {
    #[serde(rename = "protocolVersion")]
    protocol_version: u64,
}

/// The requests carried to `serve` and not answered yet but turns, by their ids' JSON text.
#[derive(Default)]
struct Owed {
    calls: BTreeSet<String>,
    /// The id of the `initialize` carried, until its answer says the version.
    initialize: Option<String>,
    v1: bool,
}

impl Owed {
    /// A line going to `serve`: a request is owed its answer.
    fn up(&mut self, line: &str) {
        let Ok(Envelope {
            id: Some(id),
            method: Some(method),
            ..
        }) = serde_json::from_str::<Envelope<'_>>(line)
        else {
            return;
        };
        let id = id.to_string();
        match method.as_ref() {
            "initialize" => self.initialize = Some(id.clone()),
            "session/prompt" if self.v1 => return,
            _ => {}
        }
        self.calls.insert(id);
    }

    /// A line coming from `serve`: an answer settles its request.
    fn down(&mut self, line: &str) {
        let Ok(Envelope {
            id: Some(id),
            method: None,
        }) = serde_json::from_str::<Envelope<'_>>(line)
        else {
            return;
        };
        let id = id.to_string();
        if self.initialize.as_ref() == Some(&id) {
            self.initialize = None;
            let chosen = serde_json::from_str::<Initialized>(line);
            self.v1 = chosen.is_ok_and(|answer| answer.result.protocol_version == 1);
        }
        self.calls.remove(&id);
    }
}

/// Carries `stdio` to `serve` and back until `serve` ends, or the client's input has ended and
/// every request carried but a turn has its answer.
///
/// # Errors
/// A side that cannot be read or written.
pub async fn carry(
    stdio: (LineSink, LineStream),
    (mut to_daemon, mut from_daemon): (LineSink, LineStream),
) -> std::io::Result<()> {
    let ended = relay(stdio, (&mut to_daemon, &mut from_daemon)).await;
    match ended {
        // The client is done: `serve` is told so by a close, and its answer waited for.
        Ok(Ended::Client) => {
            to_daemon.close().await?;
            let answered = tokio::time::timeout(CLOSE_WITHIN, async {
                while let Some(Ok(_line)) = from_daemon.next().await {}
            });
            drop(answered.await);
            Ok(())
        }
        // `serve` closed first: the answer to its close is written, if it can still be.
        Ok(Ended::Daemon) => {
            drop(to_daemon.close().await);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Which side ended a bridge that ended well.
enum Ended {
    /// The client's input ended and every request but a turn was answered.
    Client,
    /// `serve` closed the connection.
    Daemon,
}

/// Carries lines both ways until one side ends.
async fn relay(
    (mut to_stdout, mut from_stdin): (LineSink, LineStream),
    (to_daemon, from_daemon): (&mut LineSink, &mut LineStream),
) -> std::io::Result<Ended> {
    let mut owed = Owed::default();
    let mut input_ended = false;
    loop {
        if input_ended && owed.calls.is_empty() {
            return Ok(Ended::Client);
        }
        tokio::select! {
            line = from_stdin.next(), if !input_ended => match line {
                Some(line) => {
                    let line = line?;
                    owed.up(&line);
                    to_daemon.send(line).await?;
                }
                None => input_ended = true,
            },
            line = from_daemon.next() => match line {
                Some(line) => {
                    let line = line?;
                    owed.down(&line);
                    to_stdout.send(line).await?;
                }
                None => return Ok(Ended::Daemon),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Owed;

    #[test]
    fn an_answer_settles_its_request_whatever_its_result() {
        let mut owed = Owed::default();
        owed.up(r#"{"jsonrpc":"2.0","id":1,"method":"session/list","params":{}}"#);
        owed.up(r#"{"jsonrpc":"2.0","id":"a","method":"x","params":{}}"#);
        owed.up(r#"{"jsonrpc":"2.0","method":"session/cancel","params":{}}"#);
        assert_eq!(owed.calls.len(), 2, "a notification is owed nothing");
        owed.down(r#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission"}"#);
        owed.down(r#"{"jsonrpc":"2.0","id":1,"result":"text"}"#);
        owed.down(r#"{"jsonrpc":"2.0","id":"a","error":{"code":-32601,"message":"no"}}"#);
        assert!(owed.calls.is_empty());
    }

    #[test]
    fn only_a_v1_prompt_is_a_turn_not_waited_for() {
        for (version, owed_prompt) in [(1, false), (2, true)] {
            let mut owed = Owed::default();
            owed.up(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#);
            let chosen =
                format!(r#"{{"jsonrpc":"2.0","id":0,"result":{{"protocolVersion":{version}}}}}"#);
            owed.down(&chosen);
            owed.up(r#"{"jsonrpc":"2.0","id":1,"method":"session/prompt","params":{}}"#);
            assert_eq!(!owed.calls.is_empty(), owed_prompt, "version {version}");
        }
    }
}

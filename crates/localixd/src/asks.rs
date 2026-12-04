//! A harness's own program asked for its usage ([`ReadCall::Ask`](localixd_core::ReadCall), S8):
//! started from its literal argv with the base environment alone, at the head of its own process
//! group and stopped as that group (S3), spoken to one JSON-RPC message a line as the core's
//! [`Conversation`] says, every line bounded and the whole ask within one deadline (S6). Only the
//! last answer's `result` goes back to the core; nothing else the program says is kept.

use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use localixd_core::{Ask, AskFailure, Conversation, Heard};
use localixd_process::{Launch, Launched, Program};
use localixd_transport::{LineSink, LineStream};
use serde_json::Value;
use tokio::sync::oneshot;

/// How long an ask may take, its program's start included: one deadline, never a period (E5).
pub const ASK_DEADLINE: Duration = Duration::from_secs(20);

/// The longest line a program may write: an answer of plan windows is a few kilobytes.
pub const ASK_LINE_BYTES: usize = 1024 * 1024;

/// How long the program's group has between SIGTERM and SIGKILL once the ask is over.
const STOP_GRACE: Duration = Duration::from_secs(1);

/// Runs `ask`'s program and holds its conversation: the last answer's `result`.
///
/// # Errors
/// [`AskFailure`] when the program does not start, ends or says too much before the answer,
/// refuses a request, or does not answer within [`ASK_DEADLINE`].
pub async fn ask(ask: Ask) -> Result<Value, AskFailure> {
    let Some((program, args)) = ask.argv.split_first() else {
        return Err(AskFailure::NotStarted("an empty argv".to_owned()));
    };
    let started = Program::new(program).args(args).env(&ask.env);
    let launch = Launch::new(started).lines(0).grace(STOP_GRACE);
    let Launched {
        stdin,
        stdout,
        life,
    } = localixd_process::launch(&launch)
        .await
        .map_err(|error| AskFailure::NotStarted(error.to_string()))?;
    let (stop, stopped) = oneshot::channel::<()>();
    let talking = async move {
        let (mut sink, mut stream) = localixd_transport::over(stdout, stdin, ASK_LINE_BYTES);
        let talked = tokio::time::timeout(ASK_DEADLINE, talk(ask.calls, &mut sink, &mut stream))
            .await
            .unwrap_or(Err(AskFailure::Late));
        drop((sink, stream));
        // The ask is over: its program's group is stopped, whatever it is doing.
        let _ended_already = stop.send(());
        talked
    };
    let living = life.run(async move {
        drop(stopped.await);
    });
    let (talked, _ended) = tokio::join!(talking, living);
    talked
}

/// The conversation over the program's lines, until its answer, its failure or its output's end.
async fn talk(
    calls: Vec<localixd_core::AskCall>,
    sink: &mut LineSink,
    stream: &mut LineStream,
) -> Result<Value, AskFailure> {
    let (mut conversation, mut next) = Conversation::begin(calls);
    loop {
        match next {
            Heard::Write(lines) => {
                for line in lines {
                    sink.send(line).await.map_err(|_closed| AskFailure::Ended)?;
                }
            }
            Heard::Wait => {}
            Heard::Answered(result) => return Ok(result),
            Heard::Failed(failure) => return Err(failure),
        }
        next = match stream.next().await {
            Some(Ok(line)) => conversation.heard(&line),
            // A line past the bound, or output that cannot be read.
            Some(Err(_too_long)) => return Err(AskFailure::TooMuch),
            None => return Err(AskFailure::Ended),
        };
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    //! The shell's half against `/bin/sh` scripts that play a program: the answer read through
    //! its noise, an error answer, an output that ends, a program that never starts.

    use std::collections::BTreeMap;

    use localixd_core::AskCall;
    use serde_json::json;

    use super::*;

    fn asking(script: &str) -> Ask {
        let call = |method: &str, notification: bool| AskCall {
            method: method.to_owned(),
            params: None,
            notification,
        };
        Ask {
            argv: vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()],
            env: BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]),
            calls: vec![
                call("initialize", false),
                call("initialized", true),
                call("read", false),
            ],
        }
    }

    #[tokio::test]
    async fn the_last_answer_is_read_through_what_else_the_program_says() {
        let script = "read a; echo 'starting'; echo '{\"id\":1,\"result\":{}}'; read b; read c; \
                      echo '{\"method\":\"note\"}'; echo '{\"id\":3,\"result\":{\"used\":5}}'";
        let answer = ask(asking(script)).await;
        assert_eq!(answer, Ok(json!({ "used": 5 })));
    }

    #[tokio::test]
    async fn an_error_an_early_end_and_a_missing_program_are_no_answer() {
        let refused = "read a; echo '{\"id\":1,\"error\":{\"code\":-32001,\"message\":\"x\"}}'";
        assert!(matches!(
            ask(asking(refused)).await,
            Err(AskFailure::Refused { code: -32001, .. })
        ));
        assert_eq!(ask(asking("read a; exit 0")).await, Err(AskFailure::Ended));
        let mut missing = asking("");
        missing.argv = vec!["/nonexistent/program".to_owned()];
        assert!(matches!(ask(missing).await, Err(AskFailure::NotStarted(_))));
    }
}

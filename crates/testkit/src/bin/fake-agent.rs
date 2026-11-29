//! The scripted fake ACP v2 agent as a harness process on stdio, for tests of the daemon end to
//! end (`localixd_testkit::agent`). `FAKE_AGENT_STATE` is the file its sessions live in between
//! runs, `FAKE_AGENT_NAME` its name, `FAKE_AGENT_PID` a file it writes its pid to,
//! `FAKE_AGENT_AUTH=1` makes it ask for a sign-in; the rest of `FAKE_AGENT_*` in
//! `agent::Options::from_env`.
//!
//! `fake-agent bench <cwd> <sessions> <held> <historyBytes>` is the bench's harness instead: its
//! sessions made up front, the first `held` with one long history (`agent::Options::bench`).
//!
//! Exits 0 when its input ends, 3 on a `crash` prompt, 1 when it cannot start.

use localixd_testkit::agent::{self, Ended, Options};
use std::io::Write as _;
use std::process::ExitCode;

const USAGE: &str = "usage: fake-agent [bench <cwd> <sessions> <held> <historyBytes>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |key: &str| std::env::var(key).ok();
    let ran = agent::run_process(async move {
        match args.as_slice() {
            [] => agent::serve_from_env(&env).await,
            [mode, cwd, sessions, held, bytes] if mode == "bench" => {
                let number = |text: &str| {
                    text.parse::<u64>()
                        .map_err(|error| format!("{text}: {error}"))
                };
                let options = Options::bench(cwd, number(sessions)?, number(held)?, number(bytes)?);
                Ok(agent::serve(options).await)
            }
            _ => Err(USAGE.into()),
        }
    });
    ran.unwrap_or_else(|why| {
        // A failed write to stderr leaves the exit code to say it.
        let _said = writeln!(std::io::stderr(), "fake-agent: {why}");
        Ended::Failed
    })
    .into()
}

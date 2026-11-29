//! A harness that misbehaves on purpose, for the daemon's fault tests: `FAULT` says how
//! (`localixd_testkit::agent::fault`), and with none it is the fake agent (`fake-agent`).

use localixd_testkit::agent::{self, Ended, fault};
use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let env = |key: &str| std::env::var(key).ok();
    let ran = agent::run_process(async move {
        let fault = env("FAULT").unwrap_or_default();
        match fault::play(&fault, env("FAULT_PID_FILE").as_deref()).await? {
            fault::After::Exit => Ok(Ended::Closed),
            fault::After::Serve => agent::serve_from_env(&env).await,
        }
    });
    ran.unwrap_or_else(|why| {
        // A failed write to stderr leaves the exit code to say it.
        let _said = writeln!(std::io::stderr(), "fault-agent: {why}");
        Ended::Failed
    })
    .into()
}

//! `live`: the live check of a daemon with a person's own harnesses (docs/development.md "The live
//! check").
//!
//! ```text
//! live --home <LOCALIXD_HOME> --work <folder> --harness <id>=<model value> [--harness ...]
//!      [--out <folder>] [--daemon <localixd>] [--acp 1|2]
//! live --only list --home <LOCALIXD_HOME> [--daemon <localixd>] [--acp 1|2]
//! ```
//!
//! Each harness runs the scenario on a daemon of its own; the results go to
//! `<out>/<stamp>-live.{json,md}` (`benches/results/` by default). `--only list` runs only
//! `initialize`, `session/list` and the wait for its pending harnesses to settle, sends no
//! prompt and writes no file: what it saw goes to stdout as JSON. It exits 0 with no findings,
//! 1 with findings, 2 when it could not run. `--acp 1` speaks stable ACP v1 as a v1 client does
//! (every message held to v1's schema, a prompt's end its `{stopReason}` answer); 2 is the
//! default.

use localixd_conformance::Version;
use localixd_conformance::live::{self, Config, HarnessSpec, LiveError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// Where results go unless `--out` says otherwise.
const RESULTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../benches/results");

/// The one deadline of a list-only run: every harness's cold start and its first list read.
const LIST_WITHIN: Duration = Duration::from_secs(30);

/// Why the command line cannot run.
#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error("{0}")]
    Usage(String),
    #[error("{0}: {1}")]
    Folder(String, std::io::Error),
    #[error(transparent)]
    Live(#[from] LiveError),
    #[error("writing to the terminal: {0}")]
    Terminal(#[from] std::io::Error),
}

fn main() -> ExitCode {
    match run() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(refused) => {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "live: {refused}");
            ExitCode::from(2)
        }
    }
}

/// What the command line asks for.
enum Asked {
    /// The whole scenario, its results written to the folder.
    Scenario(Config, PathBuf),
    /// The list-only run.
    List(Config),
}

/// Runs what the command line asks and gives the number of findings.
fn run() -> Result<usize, Refused> {
    let (config, out) = match parse(std::env::args().skip(1))? {
        Asked::Scenario(config, out) => (config, out),
        Asked::List(config) => return list(&config),
    };
    let report = live::run(&config);
    let (json, markdown) = report.write(&out)?;
    let findings = report.findings().count();
    let mut stdout = std::io::stdout().lock();
    for finding in report.findings() {
        writeln!(
            stdout,
            "finding: {} {:?} {:?}: {}",
            finding.harness, finding.step, finding.kind, finding.detail
        )?;
    }
    writeln!(
        stdout,
        "{findings} findings\n{}\n{}",
        json.display(),
        markdown.display()
    )?;
    Ok(findings)
}

/// The list-only run: what it saw, as JSON on stdout.
fn list(config: &Config) -> Result<usize, Refused> {
    let run = live::list::run(config);
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "{}",
        serde_json::to_string_pretty(&run).map_err(LiveError::from)?
    )?;
    Ok(run.findings.len() + usize::from(!run.settled))
}

/// The run the arguments name.
fn parse(mut args: impl Iterator<Item = String>) -> Result<Asked, Refused> {
    let (mut home, mut work, mut daemon, mut out, mut only) = (None, None, None, None, None);
    let mut acp = Version::V2;
    let mut harnesses = Vec::new();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| Refused::Usage(format!("{flag} needs a value")))
        };
        match flag.as_str() {
            "--home" => home = Some(folder(&value()?)?),
            "--work" => work = Some(folder(&value()?)?),
            "--harness" => harnesses.push(HarnessSpec::parse(&value()?)?),
            "--out" => out = Some(folder(&value()?)?),
            "--daemon" => daemon = Some(PathBuf::from(value()?)),
            "--acp" => match value()?.as_str() {
                "1" => acp = Version::V1,
                "2" => acp = Version::V2,
                other => return Err(Refused::Usage(format!("--acp {other:?}; {}", usage()))),
            },
            "--only" => match value()?.as_str() {
                "list" => only = Some(()),
                other => return Err(Refused::Usage(format!("--only {other:?}; {}", usage()))),
            },
            _ => {
                return Err(Refused::Usage(format!(
                    "unknown argument {flag:?}; {}",
                    usage()
                )));
            }
        }
    }
    let home = home.ok_or_else(|| Refused::Usage(usage()))?;
    let daemon = daemon.unwrap_or_else(default_daemon);
    if only.is_some() {
        let work = work.unwrap_or_else(|| home.clone());
        let mut config = Config::new(daemon, home, work, Vec::new());
        config.answer_within = LIST_WITHIN;
        config.acp = acp;
        return Ok(Asked::List(config));
    }
    let work = work.ok_or_else(|| Refused::Usage(usage()))?;
    if harnesses.is_empty() {
        return Err(Refused::Usage(usage()));
    }
    let out = match out {
        Some(out) => out,
        None => folder(RESULTS)?,
    };
    let mut config = Config::new(daemon, home, work, harnesses);
    config.acp = acp;
    Ok(Asked::Scenario(config, out))
}

/// `path` as the absolute, real path of a folder that exists (the daemon answers a folder by its
/// real path, S2).
fn folder(path: &str) -> Result<PathBuf, Refused> {
    let real =
        std::fs::canonicalize(path).map_err(|error| Refused::Folder(path.to_owned(), error))?;
    if real.is_dir() {
        Ok(real)
    } else {
        Err(Refused::Usage(format!("{path} is not a folder")))
    }
}

/// `localixd` beside this binary (the same cargo build), or the one on PATH.
fn default_daemon() -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("localixd")))
        .filter(|path| Path::is_file(path));
    beside.unwrap_or_else(|| PathBuf::from("localixd"))
}

fn usage() -> String {
    "usage: live --home <LOCALIXD_HOME> --work <folder> --harness <id>=<model value> \
     [--harness ...] [--out <folder>] [--daemon <localixd>] [--acp 1|2] | \
     live --only list --home <LOCALIXD_HOME> [--daemon <localixd>] [--acp 1|2]"
        .to_owned()
}

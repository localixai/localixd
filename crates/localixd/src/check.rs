//! `localixd harness check <id>`: one harness started, a session made in an empty folder and
//! closed, and everything stopped; whether it runs here, how fast, and what it says it can do,
//! printed as JSON indented by two. Nothing is prompted, so nothing is spent. A harness answering
//! ACP v1 is checked through the translator, as the daemon runs it; one that speaks neither v1
//! nor v2 is said so (D3): its state `unsupported`, with the version it speaks.

mod link;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use localixd_config::resolve::{HarnessState, ResolvedHarness};
use localixd_contracts::acp::Error;
use localixd_contracts::frame::LOWER_VERSION;
use serde::Serialize;
use serde_json::{Value, json};

use crate::boot;
use crate::listing::failed;
use link::{Failed, Link};

/// How long a harness has to answer `initialize`: one deadline (E5).
const START_WITHIN: Duration = Duration::from_secs(30);

/// How long a harness has to answer each request of the session's (`session/new`, then
/// `session/close`): every probe has a deadline (S3), a harness spoken to in v1 too.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// What the check says, its keys in the report's order.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    harness: String,
    state: HarnessState,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_ms: Option<u64>,
    /// What the harness says of itself; `null` when it says nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capabilities: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_session_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    models: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Runs `localixd harness check <id>`: 0 when it ran, 1 when it did not or cannot run here, 2
/// when no harness has that id.
pub fn run(id: &str) -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return failed(&error),
    };
    let resolved = boot::home(&env).and_then(|home| runtime.block_on(boot::harnesses(&home, &env)));
    let harnesses = match resolved {
        Ok(harnesses) => harnesses.resolved,
        Err(error) => return failed(&error),
    };
    let Some(harness) = harnesses
        .iter()
        .find(|harness| harness.info.id.as_str() == id)
    else {
        drop(writeln!(
            std::io::stderr(),
            "no agent {id}; localixd harnesses lists them"
        ));
        return ExitCode::from(2);
    };
    let home = env.get("HOME").map(PathBuf::from);
    let report = runtime.block_on(check(harness, home.as_deref()));
    runtime.shutdown_background();
    match serde_json::to_string_pretty(&report) {
        Ok(text) => drop(writeln!(std::io::stdout(), "{text}")),
        Err(error) => return failed(&error),
    }
    let ran = report.error.is_none() && !matches!(report.state, HarnessState::Missing { .. });
    if ran {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Checks `harness`, started in `cwd` (the person's home, as the daemon starts harnesses).
async fn check(harness: &ResolvedHarness, cwd: Option<&Path>) -> Report {
    let mut report = Report {
        harness: harness.info.id.as_str().to_owned(),
        state: harness.state.clone(),
        start_ms: None,
        agent: None,
        capabilities: None,
        new_session_ms: None,
        models: None,
        error: None,
    };
    if matches!(harness.state, HarnessState::Missing { .. }) {
        return report;
    }
    let folder = match Scratch::make() {
        Ok(folder) => folder,
        Err(error) => {
            report.error = Some(format!("an empty folder for the session: {error}"));
            return report;
        }
    };
    let name = harness.info.name.as_str();
    let started = Instant::now();
    let mut link = match Link::start(harness, cwd).await {
        Ok(link) => link,
        Err(error) => {
            report.error = Some(format!("{name} did not start: {error}"));
            return report;
        }
    };
    let initialized = tokio::time::timeout(START_WITHIN, link.initialize()).await;
    let answer = match initialized {
        Ok(Ok(answer)) => answer,
        Ok(Err(failure)) => {
            let (why, protocol) = start_failure(name, &failure);
            if let Some(protocol) = protocol {
                report.state = HarnessState::Unsupported { protocol };
            }
            report.error = Some(said(
                name,
                &why,
                link.close().await.map(|ended| ended.stderr),
            ));
            return report;
        }
        Err(_late) => {
            let why = format!("no answer to initialize in {} s", START_WITHIN.as_secs());
            report.error = Some(said(
                name,
                &why,
                link.close().await.map(|ended| ended.stderr),
            ));
            return report;
        }
    };
    report.start_ms = Some(millis(started));
    report.agent = Some(answer.get("info").cloned().unwrap_or(Value::Null));
    report.capabilities = answer
        .get("capabilities")
        .filter(|value| !value.is_null())
        .cloned();
    let made = session(&mut link, &folder.0, &mut report).await;
    report.error = made.err();
    drop(link.close().await);
    report
}

/// A session made in `folder` and closed; the time it took and the models it offers go in
/// `report`, the error's message is the check's.
async fn session(link: &mut Link, folder: &Path, report: &mut Report) -> Result<(), String> {
    let started = Instant::now();
    let params = json!({ "cwd": folder, "mcpServers": [] });
    let made = answered(link.request("session/new", params)).await?;
    report.new_session_ms = Some(millis(started));
    report.models = models(&made);
    let session = made.get("sessionId").cloned().unwrap_or(Value::Null);
    answered(link.request("session/close", json!({ "sessionId": session }))).await?;
    Ok(())
}

/// A request's answer within [`ANSWER_WITHIN`], or why there is none.
async fn answered(request: impl Future<Output = Result<Value, Failed>>) -> Result<Value, String> {
    match tokio::time::timeout(ANSWER_WITHIN, request).await {
        Ok(answer) => answer.map_err(message),
        Err(_late) => Err(format!("no answer in {} s", ANSWER_WITHIN.as_secs())),
    }
}

/// How many models a new session offers: the options of its `model` select, when it has one.
fn models(made: &Value) -> Option<usize> {
    let options = made.get("configOptions")?.as_array()?;
    let model = options
        .iter()
        .find(|option| option.get("category").and_then(Value::as_str) == Some("model"))?;
    if model.get("type").and_then(Value::as_str) != Some("select") {
        return None;
    }
    model.get("options")?.as_array().map(Vec::len)
}

/// Why a start failed, and the ACP version the harness speaks instead of v1 or v2 when that is
/// why: the wire's refusal of another version ([`LOWER_VERSION`], naming in `supported` the
/// version the harness picked, `crate::versions`), or the harness's own `-32022` naming the
/// versions it speaks (the highest is said).
fn start_failure(name: &str, failure: &Failed) -> (String, Option<u32>) {
    let Failed::Refused(error) = failure else {
        return (message(Failed::Closed), None);
    };
    if i32::from(error.code) != LOWER_VERSION {
        return (error.message.clone(), None);
    }
    let named = error
        .data
        .as_ref()
        .and_then(|data| data.get("supported")?.as_array().cloned())
        .and_then(|supported| supported.iter().filter_map(Value::as_u64).max())
        .and_then(|highest| u32::try_from(highest).ok());
    let why = named.map_or_else(
        || format!("{name} speaks an ACP version localixd does not; it speaks v1 and v2"),
        |protocol| format!("{name} speaks ACP v{protocol}; localixd speaks v1 and v2"),
    );
    (why, Some(named.unwrap_or(0)))
}

/// A failed start as the launcher says it: what failed, then what the harness last wrote on
/// its error output, when it wrote anything.
fn said(name: &str, why: &str, stderr: Option<String>) -> String {
    match stderr.filter(|tail| !tail.is_empty()) {
        Some(tail) => format!("{name} did not start: {why}\n{tail}"),
        None => format!("{name} did not start: {why}"),
    }
}

fn message(failure: Failed) -> String {
    match failure {
        Failed::Refused(Error { message, .. }) => message,
        Failed::Closed => "the harness closed its connection".to_owned(),
    }
}

/// Milliseconds since `started`, rounded to the nearest one.
fn millis(started: Instant) -> u64 {
    let micros = started.elapsed().as_micros().saturating_add(500) / 1000;
    u64::try_from(micros).unwrap_or(u64::MAX)
}

/// An empty folder of the system's temporary one, removed with everything in it when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn make() -> std::io::Result<Self> {
        let moment = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let path =
            std::env::temp_dir().join(format!("localixd-check-{}-{moment}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A folder the harness made unremovable is the system's temporary folder's to clear.
        drop(std::fs::remove_dir_all(&self.0));
    }
}

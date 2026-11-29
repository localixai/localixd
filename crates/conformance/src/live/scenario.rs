//! One harness's live scenario, step by step, as a client drives the daemon: initialize, a session
//! naming the harness, its model and thought level set, two turns (a reply, then a file made with
//! the permissions it asks answered), the file checked, the session listed, usage read, the session
//! closed and resumed. Each step's time and the memory at three moments are kept; a step that
//! cannot go on ends the run with what it has, its findings saying why. The calls whose shapes
//! differ between ACP versions go through [`speak`], in the version the run speaks.

use super::client::Client;
use super::finding::{FindingKind, Step};
use super::measure::rss;
use super::options::{set_model, set_thought};
use super::report::{FileOutcome, HarnessRun, Memory, Timings, TurnRun};
use super::speak::{self, Prompted};
use super::wire::{Ours, WireError};
use super::{Config, HarnessSpec};
use localixd_contracts::acp::Meta;
use localixd_contracts::ext::Bare;
use localixd_contracts::ext::methods::{HarnessesList, UsageList};
use localixd_contracts::meta::{HARNESS, HarnessPick};
use std::time::{Duration, Instant};

/// How many pages of `session/list` the run follows before it says the session is not listed.
const PAGES: usize = 50;

/// Runs the scenario for `spec` on a daemon of its own.
pub(crate) fn run(config: &Config, spec: &HarnessSpec) -> HarnessRun {
    let mut run = HarnessRun {
        harness: spec.id.to_string(),
        harness_name: None,
        harness_version: None,
        daemon: None,
        model: spec.model.to_string(),
        model_set: None,
        thought_level: None,
        timings: Timings::default(),
        memory: Memory::default(),
        turns: Vec::new(),
        updates: std::collections::BTreeMap::new(),
        tool_calls: 0,
        asks: 0,
        file: FileOutcome::Missing,
        listed: None,
        usage: None,
        resumed: false,
        findings: Vec::new(),
    };
    let started = Client::start(
        &config.daemon,
        &config.home,
        &config.env,
        spec.id.as_str(),
        config.acp,
    );
    let mut client = match started {
        Ok(client) => client,
        Err(failure) => {
            let mut findings = super::finding::Findings::new(spec.id.as_str());
            findings.add(FindingKind::Missing, failure.0, None);
            run.findings = findings.take();
            return run;
        }
    };
    if let Err(error) = steps(&mut client, config, spec, &mut run) {
        client
            .findings()
            .add(FindingKind::Missing, error.to_string(), None);
    }
    run.updates = std::mem::take(&mut client.seen.updates);
    run.tool_calls = client.seen.tool_calls.len();
    run.asks = client.seen.asks;
    run.findings = client.findings().take();
    run
}

/// The steps, in order; `Ok` also when a step's answer was missing and the run ended early.
fn steps(
    client: &mut Client,
    config: &Config,
    spec: &HarnessSpec,
    run: &mut HarnessRun,
) -> Result<(), WireError> {
    let within = config.answer_within;
    client.findings().at(Step::Initialize);
    let (took, answer) = timed(|| speak::initialize(client, within))?;
    run.timings.initialize_ms = Some(took);
    let Some(daemon) = answer else { return Ok(()) };
    run.daemon = Some(daemon);
    run.memory.idle = rss(client.pid());

    client.findings().at(Step::NewSession);
    let mut meta = Meta::new();
    meta.insert(
        HARNESS.into(),
        serde_json::to_value(HarnessPick {
            id: spec.id.clone(),
        })?,
    );
    let (took, answer) = timed(|| speak::new_session(client, &config.work, meta, within))?;
    run.timings.new_session_ms = Some(took);
    let Some(session) = answer else { return Ok(()) };
    let id = session.id;
    // Once the harness runs: the version it says of itself is the daemon's word on it too.
    harness_found(client, spec, run, within)?;
    set_model(client, &id, &session.choices, spec, run, within)?;
    set_thought(client, &id, &session.choices, run, within)?;
    run.memory.after_session = rss(client.pid());

    for (step, prompt) in [Step::FirstTurn, Step::SecondTurn]
        .into_iter()
        .zip(&config.prompts)
    {
        client.findings().at(step);
        run.turns.push(turn(client, &id, prompt, config)?);
    }
    run.file = file_outcome(config);
    run.memory.after_turns = rss(client.pid());

    client.findings().at(Step::List);
    let (took, listed) = timed(|| listed(client, config, &id))?;
    run.timings.list_ms = Some(took);
    run.listed = listed;

    client.findings().at(Step::Usage);
    if let Some(usage) = client.call::<Ours<UsageList>>(&Bare::default(), within)? {
        let entry = usage
            .usage
            .into_iter()
            .find(|entry| entry.harness == spec.id);
        run.usage = entry.map(serde_json::to_value).transpose()?;
    }

    client.findings().at(Step::Close);
    speak::close(client, &id, within)?;

    client.findings().at(Step::Resume);
    let (took, resumed) = timed(|| speak::resume(client, &id, &config.work, within))?;
    run.timings.resume_ms = Some(took);
    run.resumed = resumed;
    Ok(())
}

/// The harness's name and the version the daemon found (by a version call, else as the harness
/// said it at `initialize`), from `_ai.localix/harnesses/list`, typed.
fn harness_found(
    client: &mut Client,
    spec: &HarnessSpec,
    run: &mut HarnessRun,
    within: Duration,
) -> Result<(), WireError> {
    client.findings().at(Step::Harnesses);
    let Some(list) = client.call::<Ours<HarnessesList>>(&Bare::default(), within)? else {
        return Ok(());
    };
    let found = list
        .harnesses
        .into_iter()
        .find(|one| one.summary.id == spec.id);
    if let Some(detail) = found {
        run.harness_name = Some(detail.summary.name);
        run.harness_version = detail.found;
    } else {
        let detail = format!("the daemon knows no harness {}", spec.id);
        client.findings().add(FindingKind::Scenario, detail, None);
    }
    Ok(())
}

/// One turn: the prompt sent, its answer, and its end awaited, answering what it asks. In v2 the
/// answer names the message and the turn ends at `state_update` idle; in v1 the answer, which
/// waits for the whole turn, is its end.
fn turn(
    client: &mut Client,
    id: &str,
    prompt: &str,
    config: &Config,
) -> Result<TurnRun, WireError> {
    let deadline = Instant::now() + config.turn_within;
    client.seen.begin();
    let within = match client.version() {
        crate::Version::V1 => config.turn_within,
        crate::Version::V2 => config.answer_within,
    };
    match speak::prompt(client, id, prompt, within)? {
        Prompted::Refused => {}
        Prompted::Inserted => {
            client.seen.answered();
            client.until_ended(deadline)?;
        }
        Prompted::Ended(stop) => client.seen.finished(stop),
    }
    let seen = client.seen.take();
    let ms = |at: Option<Duration>| at.map(millis);
    Ok(TurnRun {
        prompt: prompt.to_owned(),
        first_chunk_ms: seen.as_ref().and_then(|turn| ms(turn.first_chunk)),
        end_ms: seen.as_ref().and_then(|turn| ms(turn.ended)),
        stop_reason: seen.as_ref().and_then(|turn| turn.stop_reason.clone()),
        text: seen.map_or_default(|turn| turn.text),
    })
}

/// Whether `session/list` of the work folder names `id`, every page followed.
fn listed(client: &mut Client, config: &Config, id: &str) -> Result<Option<bool>, WireError> {
    let mut cursor = None;
    for _ in 0..PAGES {
        let cwd = Some(config.work.clone());
        let Some(page) = speak::list_page(client, cwd, cursor, config.answer_within)? else {
            return Ok(None);
        };
        if page.ids.iter().any(|session| session == id) {
            return Ok(Some(true));
        }
        let Some(next) = page.next else {
            break;
        };
        cursor = Some(next);
    }
    let detail = format!(
        "session/list of {} does not name {id}",
        config.work.display()
    );
    client.findings().add(FindingKind::Scenario, detail, None);
    Ok(Some(false))
}

/// What `hello.txt` in the work folder holds.
fn file_outcome(config: &Config) -> FileOutcome {
    match std::fs::read_to_string(config.work.join("hello.txt")) {
        Ok(text) if text.trim() == "hi" => FileOutcome::Hi,
        Ok(text) => FileOutcome::Other(text.chars().take(80).collect()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => FileOutcome::Missing,
        Err(error) => FileOutcome::Other(format!("unreadable: {error}")),
    }
}

/// `step`'s result and the milliseconds it took.
pub(super) fn timed<T>(step: impl FnOnce() -> Result<T, WireError>) -> Result<(f64, T), WireError> {
    let started = Instant::now();
    let value = step()?;
    Ok((millis(started.elapsed()), value))
}

/// A duration in milliseconds.
fn millis(took: Duration) -> f64 {
    took.as_secs_f64() * 1000.0
}

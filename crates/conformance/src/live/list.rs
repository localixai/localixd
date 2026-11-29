//! The live check's list-only run (`live --only list`): `initialize`, the harnesses as the daemon
//! found them, one `session/list` of everything, then a wait, with one deadline, until
//! `_ai.localix/sessions/pending` names nothing still read, and a second list that must name
//! nothing pending. No session is made and no prompt is
//! sent, so a run costs no harness any of its plan; it is the loop for the index's first reads.
//! It speaks the run's ACP version (`--acp 1` makes it a v1 client, [`speak`]).

use super::Config;
use super::client::Client;
use super::finding::{Finding, FindingKind, Findings, Step};
use super::speak;
use super::wire::{Ours, WireError};
use localixd_contracts::ext::Bare;
use localixd_contracts::ext::methods::HarnessesList;
use localixd_contracts::ext::sessions::{SessionsPending, SessionsReadFailure};
use localixd_contracts::meta::{ListMeta, MetaKey};
use serde::Serialize;
use std::time::Instant;

/// What a list-only run saw.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRun {
    /// Each harness the daemon knows, `<id> <state>`, as `_ai.localix/harnesses/list` told it.
    pub harnesses: Vec<String>,
    /// What the list's answer named still read.
    pub pending: Vec<String>,
    /// Whether a `_ai.localix/sessions/pending` naming nothing came by the deadline (or the
    /// answer named nothing pending).
    pub settled: bool,
    /// The reads the daemon said failed, `<harness> <code>: <message>`.
    pub failed: Vec<String>,
    /// Milliseconds from the list's request to the pending wait's end.
    pub took_ms: Option<f64>,
    /// What went wrong on the wire, the wait's deadline among them.
    pub findings: Vec<Finding>,
}

/// Runs the list-only check on one daemon of `config`'s.
#[must_use]
pub fn run(config: &Config) -> ListRun {
    let mut run = ListRun::default();
    let started = Client::start(
        &config.daemon,
        &config.home,
        &config.env,
        "list",
        config.acp,
    );
    let mut client = match started {
        Ok(client) => client,
        Err(failure) => {
            let mut findings = Findings::new("list");
            findings.add(FindingKind::Missing, failure.0, None);
            run.findings = findings.take();
            return run;
        }
    };
    if let Err(error) = steps(&mut client, config, &mut run) {
        let pending = client.seen.pending.as_ref().map_or_else(Vec::new, names);
        let detail = format!("{error}; still pending: {pending:?}");
        client.findings().add(FindingKind::Missing, detail, None);
    }
    if let Some(told) = &client.seen.pending {
        run.failed = told.failed.iter().flatten().map(said).collect();
    }
    run.findings = client.findings().take();
    run
}

fn steps(client: &mut Client, config: &Config, run: &mut ListRun) -> Result<(), WireError> {
    let within = config.answer_within;
    let deadline = Instant::now() + within;
    client.findings().at(Step::Initialize);
    if speak::initialize(client, within)?.is_none() {
        return Ok(());
    }
    client.findings().at(Step::Harnesses);
    if let Some(list) = client.call::<Ours<HarnessesList>>(&Bare::default(), within)? {
        run.harnesses = list
            .harnesses
            .iter()
            .map(|one| format!("{} {:?}", one.summary.id, one.summary.state))
            .collect();
    }
    client.findings().at(Step::List);
    let started = Instant::now();
    let Some(page) = speak::list_page(client, None, None, within)? else {
        return Ok(());
    };
    let list = page
        .meta
        .as_ref()
        .and_then(|meta| meta.get(MetaKey::List.as_str()))
        .map(|list| serde_json::from_value::<ListMeta>(list.clone()));
    let pending = match list {
        Some(Ok(list)) => list.pending.unwrap_or_default(),
        Some(Err(error)) => {
            let detail = format!("session/list's ai.localix/list does not parse: {error}");
            client.findings().add(FindingKind::Parse, detail, None);
            return Ok(());
        }
        None => {
            let detail = "session/list's answer has no ai.localix/list".to_owned();
            client.findings().add(FindingKind::Scenario, detail, None);
            return Ok(());
        }
    };
    run.pending = pending.iter().map(ToString::to_string).collect();
    client.findings().at(Step::Pending);
    if !pending.is_empty() {
        client.until(deadline, |seen| {
            seen.pending
                .as_ref()
                .is_some_and(|told| told.pending.is_empty())
        })?;
    }
    run.settled = true;
    run.took_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
    // Listed again once settled: nothing is pending, and no harness that cannot run is started.
    client.findings().at(Step::List);
    let again = speak::list_page(client, None, None, within)?;
    let still = again
        .and_then(|page| page.meta)
        .and_then(|meta| meta.get(MetaKey::List.as_str()).cloned())
        .and_then(|list| serde_json::from_value::<ListMeta>(list).ok())
        .and_then(|list| list.pending);
    if let Some(still) = still {
        let detail = format!("a list after the wait still names pending: {still:?}");
        client.findings().add(FindingKind::Scenario, detail, None);
    }
    Ok(())
}

/// The harnesses a pending notification names.
fn names(told: &SessionsPending) -> Vec<String> {
    told.pending.iter().map(ToString::to_string).collect()
}

/// A failed read as the run reports it.
fn said(failed: &SessionsReadFailure) -> String {
    format!(
        "{} {}: {}",
        failed.harness,
        i64::from(failed.code),
        failed.message
    )
}

//! The workloads, each one run of one daemon from its start in a fresh folder: what it measures
//! goes into [`Runs`] under the metric's name, one value a run.

use crate::client::{initialize, listed, new_session, open_tail, turn, walk};
use crate::daemon::Daemon;
use crate::home::{Home, Store};
use crate::stats::{mib, millis, ms, quantile_of};
use crate::{Failure, Plan};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::time::Instant;

/// The daemon's values: per metric, one a run.
pub(crate) type Runs = BTreeMap<&'static str, Vec<f64>>;

/// The daemon to measure: its name and the command that starts it.
#[derive(Debug, Clone)]
pub(crate) struct Subject {
    /// `localixd`.
    pub(crate) name: &'static str,
    /// The program and the arguments before `acp`.
    pub(crate) command: Vec<OsString>,
}

/// Adds one run's `value` of `metric`.
fn put(runs: &mut Runs, metric: &'static str, value: f64) {
    runs.entry(metric).or_default().push(value);
}

/// (2) From spawn to the answer of `initialize`: cold, the first start in a fresh folder (no
/// store yet), and warm, a later start in a folder a start already made.
pub(crate) fn start(subject: &Subject, plan: &Plan, runs: &mut Runs) -> Result<(), Failure> {
    let cold = Home::new(&plan.harness, Store::EMPTY)?;
    let (mut daemon, spawned) = Daemon::spawn(&subject.command, &cold)?;
    initialize(&mut daemon)?;
    put(runs, "start_cold_ms", ms(spawned.elapsed()));
    drop(daemon);
    for _ in 0..plan.warm_starts {
        let (mut daemon, spawned) = Daemon::spawn(&subject.command, &cold)?;
        initialize(&mut daemon)?;
        put(runs, "start_warm_ms", ms(spawned.elapsed()));
    }
    Ok(())
}

/// (1), (4), (7): memory and CPU at rest after the start, then `plan.held` sessions of a
/// `plan.history_bytes` history each opened from their tail and held, the time of each opening,
/// and memory and CPU at rest with them held.
pub(crate) fn held(subject: &Subject, plan: &Plan, runs: &mut Runs) -> Result<(), Failure> {
    let store = Store {
        sessions: plan.held,
        held: plan.held,
        history_bytes: plan.history_bytes,
    };
    let home = Home::new(&plan.harness, store)?;
    let (mut daemon, _) = Daemon::spawn(&subject.command, &home)?;
    initialize(&mut daemon)?;
    at_rest(
        &mut daemon,
        plan,
        runs,
        ["idle_rss_mb", "idle_cpu_ms", "idle_messages"],
    )?;

    listed(&mut daemon)?;
    let ids = walk(&mut daemon)?;
    if ids.len() != usize::try_from(plan.held).unwrap_or(usize::MAX) {
        return Err(Failure::new(format!(
            "{} sessions listed of {}",
            ids.len(),
            plan.held
        )));
    }
    let work = home.work();
    let mut opens = Vec::with_capacity(ids.len());
    for id in &ids {
        let at = Instant::now();
        open_tail(&mut daemon, id, &work)?;
        opens.push(ms(at.elapsed()));
    }
    let p50 = quantile_of(&opens, 500).ok_or_else(|| Failure::new("no session opened"))?;
    put(runs, "tail_open_p50_ms", p50);
    let most = quantile_of(&opens, 1000).unwrap_or(p50);
    put(runs, "tail_open_max_ms", most);
    at_rest(
        &mut daemon,
        plan,
        runs,
        ["held_rss_mb", "held_cpu_ms", "held_messages"],
    )?;
    Ok(())
}

/// Lets the daemon settle, then measures `plan.idle` of rest: resident memory at its end, CPU
/// time spent in it, and the messages it sent meanwhile, under `names`.
fn at_rest(
    daemon: &mut Daemon,
    plan: &Plan,
    runs: &mut Runs,
    [rss, cpu, said]: [&'static str; 3],
) -> Result<(), Failure> {
    daemon.quiet(plan.settle)?;
    let before = daemon.sample()?;
    let heard = daemon.quiet(plan.idle)?;
    let after = daemon.sample()?;
    put(runs, rss, mib(after.rss_kb));
    put(
        runs,
        cpu,
        millis(after.cpu_ms.saturating_sub(before.cpu_ms)),
    );
    if !heard.is_empty() {
        crate::say(&format!("{said}: heard {heard:?}"));
    }
    put(
        runs,
        said,
        millis(u64::try_from(heard.len()).unwrap_or(u64::MAX)),
    );
    Ok(())
}

/// (3) One prompt's round trip through the fake harness (`say ping`: one message, then idle),
/// after `plan.warm_turns` turns, over `plan.rounds` turns: its p50 and p99.
pub(crate) fn prompt(subject: &Subject, plan: &Plan, runs: &mut Runs) -> Result<(), Failure> {
    let home = Home::new(&plan.harness, Store::EMPTY)?;
    let (mut daemon, _) = Daemon::spawn(&subject.command, &home)?;
    initialize(&mut daemon)?;
    let session = new_session(&mut daemon, &home.work())?;
    for _ in 0..plan.warm_turns {
        turn(&mut daemon, &session, "say warm")?;
    }
    let mut trips = Vec::with_capacity(plan.rounds);
    for _ in 0..plan.rounds {
        let at = Instant::now();
        turn(&mut daemon, &session, "say ping")?;
        trips.push(ms(at.elapsed()));
    }
    let p50 = quantile_of(&trips, 500).ok_or_else(|| Failure::new("no turn ran"))?;
    put(runs, "prompt_p50_ms", p50);
    put(
        runs,
        "prompt_p99_ms",
        quantile_of(&trips, 990).unwrap_or(p50),
    );
    Ok(())
}

/// (5) `session/list` of `plan.listed` sessions: the harness's whole list read once (the first
/// read, from the first `session/list` until nothing is pending), then every page of the list
/// from the daemon's memory, `plan.walks` times: the p50 of a whole walk.
pub(crate) fn list(subject: &Subject, plan: &Plan, runs: &mut Runs) -> Result<(), Failure> {
    let store = Store {
        sessions: plan.listed,
        ..Store::EMPTY
    };
    let home = Home::new(&plan.harness, store)?;
    let (mut daemon, _) = Daemon::spawn(&subject.command, &home)?;
    initialize(&mut daemon)?;
    let at = Instant::now();
    listed(&mut daemon)?;
    put(runs, "list_first_read_ms", ms(at.elapsed()));
    let mut walks = Vec::with_capacity(plan.walks);
    for _ in 0..plan.walks {
        let at = Instant::now();
        let ids = walk(&mut daemon)?;
        walks.push(ms(at.elapsed()));
        if ids.len() != usize::try_from(plan.listed).unwrap_or(usize::MAX) {
            return Err(Failure::new(format!(
                "{} sessions listed of {}",
                ids.len(),
                plan.listed
            )));
        }
    }
    let p50 = quantile_of(&walks, 500).ok_or_else(|| Failure::new("no walk ran"))?;
    put(runs, "list_all_p50_ms", p50);
    Ok(())
}

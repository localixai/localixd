//! The core simulated (AGENTS.md V2): runs of many seeds, each clients and harnesses in an
//! interleaving its seed picks, held to the invariants every run keeps; a seed run twice is the
//! same run, every input and effect. A failing seed is said with the line that replays it:
//! `LOCALIXD_SIM_SEED=<seed> cargo test -p localixd-testkit --test sim`.

#![allow(
    clippy::panic,
    reason = "test code: a broken invariant is the test's failure"
)]

use localixd_testkit::{Run, simulate};

/// Steps a run takes before the daemon ends (240: the steps of wave 3's files, git, machine and
/// idle stops took a share, and each family keeps its floor below).
const STEPS: usize = 240;

/// Seeds a run of the suite tries, when none is named.
const SEEDS: u64 = 300;

/// What a run must keep, beyond the log's own invariants.
fn check(seed: u64, run: &Run) -> Result<(), String> {
    run.log().check(run.open())?;
    if !run.world().exited() {
        return Err("the core never said exit after shutdown".into());
    }
    if !run.world().running().is_empty() {
        return Err(format!(
            "harnesses still run after exit: {:?}",
            run.world().running()
        ));
    }
    if run.world().pending() != 0 {
        return Err("outcomes left after the run settled".into());
    }
    if run.core().sessions().announcing() != 0 {
        return Err("a session/new that got its id was never answered".into());
    }
    let again = simulate(seed, STEPS);
    if again.log() != run.log() {
        return Err("the same seed gave another run".into());
    }
    Ok(())
}

fn seeds() -> Vec<u64> {
    std::env::var("LOCALIXD_SIM_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .map_or_else(|| (0..SEEDS).collect(), |seed| vec![seed])
}

#[test]
fn every_seed_keeps_the_invariants_and_replays_exactly() {
    for seed in seeds() {
        let run = simulate(seed, STEPS);
        if let Err(why) = check(seed, &run) {
            panic!(
                "seed {seed}: {why}\n  replay: LOCALIXD_SIM_SEED={seed} cargo test -p localixd-testkit --test sim"
            );
        }
    }
}

#[test]
fn the_runs_reach_what_they_are_meant_to() {
    // A simulation that never made a session, or never saw a harness crash mid-request, would
    // pass its invariants vacuously: the seeds together must reach both.
    let (mut made, mut failed) = (0, 0);
    for seed in 0..SEEDS {
        let run = simulate(seed, STEPS);
        for ((_, _), answers) in &run.log().answers {
            for answer in answers {
                match answer {
                    Ok(result) if result.get("sessionId").is_some() => made += 1,
                    Err(-32603) => failed += 1,
                    Ok(_) | Err(_) => {}
                }
            }
        }
    }
    assert!(made > 100, "sessions made: {made}");
    assert!(failed > 0, "no request failed by a harness's crash");
}

#[test]
fn the_runs_reach_the_list_and_the_outside() {
    // The session list's steps reach what they are meant to: lists answered, writes outside heard
    // by the watch, and changes told; the cursor order is `Log::check`'s.
    let (mut lists, mut heard, mut told) = (0, 0, 0);
    for seed in 0..SEEDS {
        let run = simulate(seed, STEPS);
        let log = run.log();
        lists += log
            .answers
            .values()
            .flatten()
            .filter(|answer| {
                answer
                    .as_ref()
                    .is_ok_and(|result| result["_meta"].get("ai.localix/list").is_some())
            })
            .count();
        heard += log
            .trace
            .iter()
            .filter(|line| line.contains("Watch(Names"))
            .count();
        told += log.list_cursors.values().map(Vec::len).sum::<usize>();
    }
    assert!(lists > 100, "lists answered: {lists}");
    assert!(heard > 20, "outside writes heard: {heard}");
    assert!(told > 100, "changes told: {told}");
}

#[test]
fn the_runs_open_and_prompt_the_sessions_they_made() {
    // The sessions' steps reach the sessions: opened again (from now, the start or a tail) and
    // prompted, answered as the daemon answers them, each once (`Log::check`).
    let (mut opened, mut prompted) = (0, 0);
    for seed in 0..SEEDS {
        let run = simulate(seed, STEPS);
        let log = run.log();
        for (key, method) in &log.asked {
            let answered = log
                .answers
                .get(key)
                .is_some_and(|answers| answers.iter().all(Result::is_ok));
            match method.as_str() {
                "session/resume" if answered => opened += 1,
                "session/prompt" if answered => prompted += 1,
                _ => {}
            }
        }
    }
    assert!(opened > 50, "sessions opened: {opened}");
    assert!(prompted > 50, "sessions prompted: {prompted}");
}

#[test]
fn the_runs_stop_idle_harnesses_crash_them_and_start_them_again() {
    // The pool's steps reach the pool: a harness nothing holds is stopped at its moment, one
    // that ends is started again on its next use, never beside a process of it still running
    // (`Log::check`), and the machine's own methods are answered.
    let (mut parked, mut restarted, mut machine) = (0, 0, 0);
    for seed in 0..SEEDS {
        let run = simulate(seed, STEPS);
        let log = run.log();
        parked += log
            .trace
            .iter()
            .filter(|line| line.contains("harness.parked"))
            .count();
        let spawns = log
            .trace
            .iter()
            .filter(|line| line.starts_with("Spawn("))
            .count();
        restarted += spawns.saturating_sub(1);
        machine += log
            .asked
            .iter()
            .filter(|(key, method)| {
                method.starts_with("_ai.localix/") && log.answers.contains_key(key)
            })
            .count();
    }
    assert!(parked > 20, "idle harnesses stopped: {parked}");
    assert!(restarted > 50, "harnesses started again: {restarted}");
    assert!(
        machine > 100,
        "files, git and machine calls answered: {machine}"
    );
}

#[test]
fn a_harness_installed_while_nobody_listened_is_found_when_a_client_comes() {
    use localixd_contracts::ids::HarnessId;
    use localixd_testkit::Op;
    let mut run = Run::new(1);
    let found = HarnessId::try_from("found".to_owned()).unwrap();
    run.apply(Op::Open);
    assert!(!run.world().follows(&found));
    // The first client to listen checks the machine: what was installed meanwhile is found and
    // its sessions folder followed, with no refresh and no restart.
    run.apply(Op::Initialize(0));
    run.settle_in_order();
    assert!(run.world().follows(&found), "no refresh needed");
    // A refresh checks again, and so does a change in an install folder; neither changes more.
    run.apply(Op::Refresh(0));
    run.settle_in_order();
    run.apply(Op::Install);
    run.settle_in_order();
    assert!(run.world().follows(&found));
    let checks = run
        .log()
        .trace
        .iter()
        .filter(|line| line.contains("Harnesses(Ok"))
        .count();
    assert_eq!(
        checks, 3,
        "the first listener's check, the refresh's and the install's"
    );
}

#[test]
fn the_runs_refresh_the_harnesses_and_hear_their_install_folders() {
    // A client's refresh is answered with the harness found since, and a change in a folder a
    // harness is installed in checks again without being asked.
    let (mut refreshed, mut heard) = (0, 0);
    for seed in 0..SEEDS {
        let run = simulate(seed, STEPS);
        let log = run.log();
        refreshed += log
            .asked
            .iter()
            .filter(|(key, method)| {
                *method == "_ai.localix/harnesses/refresh" && log.answers.contains_key(key)
            })
            .count();
        heard += log
            .trace
            .iter()
            .filter(|line| line.contains("Install {"))
            .count();
    }
    assert!(refreshed > 50, "refreshes answered: {refreshed}");
    assert!(heard > 20, "install folders heard: {heard}");
}

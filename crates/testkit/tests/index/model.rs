//! The list against its model (V1; Bun `daemon-session-list.test.ts`, "a list patched from
//! events"): after any sequence of sessions made by the daemon (listed from their first prompt,
//! as the harness keeps them from then), sessions made, continued and deleted outside, a slow harness and a moving clock, once every read has landed and the folder
//! is quiet, a fresh `session/list` equals what the harnesses' own sessions are, and so does the
//! list a client patched from `_ai.localix/sessions/changed` alone.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_core::index::OUTSIDE_QUIET_MS;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use serde_json::{Value, json};

use crate::driver::{ALPHA, BETA, Daemon};
use crate::heard::turn_of;

/// The daemon's seed, so a failure repeats.
const SEED: u64 = 20_261_128;

#[derive(Debug, Clone)]
enum Step {
    /// A client makes a session.
    New,
    /// It prompts one it made (by its place among those): listed from its first turn.
    Prompt(usize),
    /// The harness's own command line makes one.
    OutsideMade,
    /// It continues one it made (by its place among those).
    OutsideContinued(usize),
    /// It deletes one it made.
    OutsideDeleted(usize),
    /// A client lists.
    List,
    /// `alpha` answers late, from now until released.
    Hold,
    Release,
    /// The clock moves on.
    Tick(u64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => Just(Step::New),
        2 => (0..8_usize).prop_map(Step::Prompt),
        3 => Just(Step::OutsideMade),
        3 => (0..8_usize).prop_map(Step::OutsideContinued),
        2 => (0..8_usize).prop_map(Step::OutsideDeleted),
        1 => Just(Step::List),
        1 => Just(Step::Hold),
        1 => Just(Step::Release),
        2 => (0..4_000_u64).prop_map(Step::Tick),
    ]
}

/// What a list shows that both sides know alike: the id, the folder, the title, the turn.
fn shown(entries: impl IntoIterator<Item = Value>) -> Vec<String> {
    let mut shown: Vec<String> = entries
        .into_iter()
        .map(|entry| {
            format!(
                "{} {} {} {}",
                entry["sessionId"].as_str().unwrap_or(""),
                entry["cwd"].as_str().unwrap_or(""),
                entry["title"].as_str().unwrap_or(""),
                turn_of(&entry)
            )
        })
        .collect();
    shown.sort();
    shown
}

/// What the harnesses' own sessions are, as the list shows them.
fn truth(daemon: &Daemon) -> Vec<String> {
    let mut truth: Vec<String> = [ALPHA, BETA]
        .into_iter()
        .flat_map(|id| {
            daemon.agents[&crate::driver::harness(id)]
                .all()
                .iter()
                .map(move |session| (id, session.clone()))
        })
        .map(|(id, session)| {
            let ours = daemon.id_of(id, &session.id).map_or_else(
                || format!("unknown {}", session.id),
                |id| id.as_str().to_owned(),
            );
            let title = session.title.unwrap_or_default();
            format!("{ours} {} {title} idle", session.cwd)
        })
        .collect();
    truth.sort();
    truth
}

/// A client's list patched from the changes it heard, in order.
fn patched(changes: &[Value]) -> Vec<Value> {
    let mut list: BTreeMap<String, Value> = BTreeMap::new();
    for change in changes {
        let id = change["sessionId"].as_str().unwrap_or("").to_owned();
        if change["op"] == "deleted" {
            list.remove(&id);
        } else {
            list.insert(id, change["session"].clone());
        }
    }
    list.into_values().collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_list_patched_from_events_equals_a_fresh_list_and_the_harnesses_own(
        steps in proptest::collection::vec(step(), 0..40)
    ) {
        let mut daemon = Daemon::new();
        let actor = daemon.client(DeviceGrant::owner());
        let reader = daemon.client(DeviceGrant::owner());
        daemon.list(reader, json!({}));
        let mut outside: Vec<String> = Vec::new();
        let mut made: Vec<Value> = Vec::new();
        for (at, step) in steps.into_iter().enumerate() {
            match step {
                Step::New => {
                    let params = json!({ "cwd": "/work", "mcpServers": [] });
                    if let Ok(answered) = daemon.request(actor, "session/new", params) {
                        made.push(answered["sessionId"].clone());
                    }
                }
                Step::Prompt(pick) if !made.is_empty() => {
                    let id = made[pick % made.len()].clone();
                    let prompt = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": "hi" }] });
                    let _answered = daemon.request(actor, "session/prompt", prompt);
                }
                Step::OutsideMade => {
                    let made = daemon.agent(ALPHA).new_session("/work/outside");
                    daemon.say(&[format!("{made}.jsonl")]);
                    outside.push(made);
                }
                Step::OutsideContinued(pick) if !outside.is_empty() => {
                    let id = outside[pick % outside.len()].clone();
                    daemon.agent(ALPHA).continued(&id, &format!("o{at}"));
                    daemon.say(&[format!("{id}.jsonl")]);
                }
                Step::OutsideDeleted(pick) if !outside.is_empty() => {
                    let id = outside.remove(pick % outside.len());
                    daemon.agent(ALPHA).deleted(&id);
                    daemon.say(&[format!("{id}.jsonl")]);
                }
                Step::Prompt(_) | Step::OutsideContinued(_) | Step::OutsideDeleted(_) => {}
                Step::List => {
                    daemon.list(actor, json!({}));
                }
                Step::Hold => daemon.hold(ALPHA),
                Step::Release => daemon.release(ALPHA),
                Step::Tick(millis) => daemon.tick(millis),
            }
        }
        // Every read lands, and the folder is quiet: each outside turn is over.
        daemon.release(ALPHA);
        daemon.tick(OUTSIDE_QUIET_MS);
        let fresh = shown(daemon.list_all(actor));
        prop_assert_eq!(&fresh, &truth(&daemon));
        prop_assert_eq!(&shown(patched(&daemon.changes(reader))), &fresh);
    }
}

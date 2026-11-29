//! Every wait on `pending` ends (V1, map LXD-002): after any sequence of lists by two clients,
//! harnesses that answer late, refuse `initialize` in another version or as one that did not
//! start, answer `session/list` with an error or with no session list, and sessions made on
//! them, once every answer has landed each harness a list named `pending` is later told no longer
//! pending to that client, whole or failed: no client waits forever.

use localixd_contracts::frame::ToClient;
use localixd_core::ConnId;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use serde_json::{Value, json};

use crate::driver::{ALPHA, BETA, Daemon, harness};
use crate::fault::Fault;
use crate::heard::meta_of;
use crate::owner;

const PENDING: &str = "_ai.localix/sessions/pending";

#[derive(Debug, Clone)]
enum Step {
    /// A client (of two) lists.
    List(usize),
    /// A harness fails from now on, as the fault says.
    Fail(&'static str, Fault),
    /// A harness fails no more.
    Heal(&'static str),
    /// A harness answers late, from now until released.
    Hold(&'static str),
    Release(&'static str),
    /// A client makes a session on a harness.
    New(&'static str),
    /// The clock moves on.
    Tick(u64),
}

fn which() -> impl Strategy<Value = &'static str> {
    prop_oneof![Just(ALPHA), Just(BETA)]
}

fn fault() -> impl Strategy<Value = Fault> {
    prop_oneof![
        Just(Fault::Initialize(-32022)),
        Just(Fault::Initialize(-32603)),
        Just(Fault::List(-32000, "unreadable")),
        Just(Fault::Page),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..2_usize).prop_map(Step::List),
        2 => (which(), fault()).prop_map(|(id, fault)| Step::Fail(id, fault)),
        1 => which().prop_map(Step::Heal),
        1 => which().prop_map(Step::Hold),
        1 => which().prop_map(Step::Release),
        1 => which().prop_map(Step::New),
        1 => (0..90_000_u64).prop_map(Step::Tick),
    ]
}

/// Each list answer a client was given, by its place in what was sent, with what it named
/// pending.
type Lists = Vec<(ConnId, usize, Vec<String>)>;

fn list(daemon: &mut Daemon, conn: ConnId, lists: &mut Lists) {
    let page = daemon.list(conn, json!({}));
    let pending: Vec<String> = meta_of(&page)["pending"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    // The answer is the last frame sent to `conn` that answers a request.
    let at = daemon
        .sent
        .iter()
        .rposition(|(to, frame)| *to == conn && matches!(frame, ToClient::Answer { .. }))
        .unwrap();
    lists.push((conn, at, pending));
}

fn play(daemon: &mut Daemon, clients: &[ConnId], step: Step, lists: &mut Lists) {
    match step {
        Step::List(n) => list(daemon, clients[n], lists),
        Step::Fail(id, fault) => {
            daemon.faults.insert(harness(id), fault);
        }
        Step::Heal(id) => {
            daemon.faults.remove(&harness(id));
        }
        Step::Hold(id) => daemon.hold(id),
        Step::Release(id) => daemon.release(id),
        Step::New(id) => {
            let pick = json!({ "cwd": "/work", "mcpServers": [], "_meta": { "ai.localix/harness": { "id": id } } });
            let _ = daemon.request(clients[0], "session/new", pick);
        }
        Step::Tick(millis) => daemon.tick(millis),
    }
}

/// Whether, after `at`, `conn` was told `name` is no longer pending.
fn told_ended(daemon: &Daemon, conn: ConnId, at: usize, name: &str) -> bool {
    daemon.sent.iter().skip(at + 1).any(|(to, frame)| {
        let ToClient::Notify { method, params } = frame else {
            return false;
        };
        *to == conn
            && *method == PENDING
            && !params["pending"]
                .as_array()
                .is_some_and(|names| names.iter().any(|one| one == name))
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(20_261_129),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn every_client_waiting_on_pending_is_told_its_end(
        steps in proptest::collection::vec(step(), 1..40)
    ) {
        let mut daemon = Daemon::new();
        daemon.agent(ALPHA).new_session("/work");
        let clients = [daemon.client(owner()), daemon.client(owner())];
        let mut lists = Lists::new();
        for step in steps {
            play(&mut daemon, &clients, step, &mut lists);
        }
        list(&mut daemon, clients[1], &mut lists);
        daemon.release(ALPHA);
        daemon.release(BETA);
        for (conn, at, pending) in &lists {
            for name in pending {
                prop_assert!(
                    told_ended(&daemon, *conn, *at, name),
                    "{name} named pending at {at} and never told ended"
                );
            }
        }
    }
}

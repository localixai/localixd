//! The session list's hot paths, with budgets (V7): a page of `session/list` from the index of
//! 10,000 sessions, filtered by a project's folder, and a whole list of 10,000 read again with
//! 1,000 of them changed, each told to a client. `cargo bench -p localixd-core --bench index`
//! fails when a median is over its budget.
//!
//! The budgets: the core is one task for every connection (P2), so what a call costs is what
//! every other client waits. A page is asked when a person opens a project: 2 ms keeps it inside
//! a tenth of a phone's 16 ms frame with 10,000 sessions in memory, most of them in other
//! folders (the walk passes them). A burst of 1,000 is a whole list read again after the watch
//! dropped its events (the system's queue overflowed), once in a long while: 25 ms, about one
//! frame and a half, for 10,000 entries read (the page's own copy included) and 1,000
//! `updated` sent.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{AskId, Inbound, ReqId, ToHarness};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::store::SessionRecord;
use localixd_contracts::time::Now;
use localixd_core::{
    Boot, ClientEvent, ConnId, Core, Effect, HarnessConn, HarnessEntry, Input, Launch, StoreAnswer,
    StoreCall, WatchEvent,
};
use serde_json::{Value, json};

const PAGE: Duration = Duration::from_millis(2);
const BURST: Duration = Duration::from_millis(25);
const SESSIONS: usize = 10_000;

#[expect(
    clippy::panic,
    reason = "a bench cannot measure a fixture that does not hold"
)]
fn must<T>(value: Option<T>, what: &str) -> T {
    value.unwrap_or_else(|| panic!("the bench's fixture failed: {what}"))
}

fn alpha() -> HarnessId {
    must(HarnessId::try_from("alpha".to_owned()).ok(), "a harness id")
}

fn core() -> Core {
    let summary = HarnessSummary {
        id: alpha(),
        name: "Alpha".to_owned(),
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    let launch = Launch {
        argv: vec!["alpha".to_owned()],
        env: BTreeMap::new(),
    };
    Core::new(Boot {
        version: "0.1.0".to_owned(),
        harnesses: vec![HarnessEntry {
            summary,
            launch: Some(launch),
            sessions_dir: Some("/sessions/alpha".to_owned()),
            checked: localixd_core::Checked::default(),
        }],
        default_harness: Some(alpha()),
        harness_idle_ms: localixd_core::harnesses::IDLE_MS,
        seed: 1,
        wall_ms: 1_764_288_000_000,
        access: localixd_core::access::Settings::default(),
        facts: BTreeMap::new(),
        learn_in: None,
        limits: BTreeMap::new(),
        rules: BTreeMap::new(),
    })
}

/// A page of the harness's list: `count` sessions, a tenth in `/work/project`, at moment `at`.
fn page(count: usize, at: u64) -> Value {
    let sessions: Vec<Value> = (0..count)
        .map(|n| {
            let cwd = if n % 10 == 0 { "/work/project/web".to_owned() } else { format!("/work/other-{}", n % 97) };
            json!({ "sessionId": format!("h-{n}"), "cwd": cwd, "updatedAt": format!("2026-11-28T10:{:02}:{:02}.{:03}Z", at % 60, n / 1000 % 60, n % 1000) })
        })
        .collect();
    json!({ "sessions": sessions })
}

/// What a step asked: of a harness, and of the store.
type Asks = (Vec<(HarnessConn, AskId)>, Vec<(AskId, StoreCall)>);

/// The asks a step sent a harness, and the store's calls.
fn asks(effects: impl Iterator<Item = Effect>) -> Asks {
    let (mut harness, mut store) = (Vec::new(), Vec::new());
    for effect in effects {
        if let Effect::Harness(
            conn,
            ToHarness::Initialize { ask, .. } | ToHarness::Request { ask, .. },
        ) = effect
        {
            harness.push((conn, ask));
        } else if let Effect::Store(ask, call) = effect {
            store.push((ask, call));
        }
    }
    (harness, store)
}

fn answer(conn: HarnessConn, ask: AskId, result: Value) -> Input {
    Input::from_harness(
        conn,
        Inbound::Answer {
            ask,
            result: Ok(result),
        },
    )
}

fn request(req: u64, method: &str, params: Value) -> Input {
    let frame = Inbound::Request {
        req: ReqId::new(req),
        method: method.to_owned(),
        params,
    };
    Input::from_client(ConnId::new(1), frame)
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let now = Now::from_millis(1);
    let mut core = core();
    let opened = Input::Client(
        ConnId::new(1),
        ClientEvent::Opened(Box::new(DeviceGrant::owner())),
    );
    core.on(now, opened).for_each(drop);
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "bench", "version": "0" } });
    core.on(now, request(1, "initialize", init)).for_each(drop);
    // The first list starts the read: the harness starts, answers `initialize`, then one page
    // of every session, whose ids the store makes.
    let (started, _) = asks(core.on(now, request(2, "session/list", json!({}))));
    let (conn, init) = must(started.first().copied(), "the harness asked initialize");
    let ready = json!({ "protocolVersion": 2, "info": { "name": "alpha", "version": "0" } });
    let (listed, _) = asks(core.on(now, answer(conn, init, ready)));
    let (_, ask) = must(listed.first().copied(), "the harness asked session/list");
    let (_, stored) = asks(core.on(now, answer(conn, ask, page(SESSIONS, 0))));
    let (ask, call) = must(stored.into_iter().next(), "the store asked for records");
    let StoreCall::Records(keys) = call else {
        return ExitCode::FAILURE;
    };
    let records = keys
        .into_iter()
        .enumerate()
        .map(|(n, key)| SessionRecord {
            id: SessionId::new(format!("s-{n}")),
            harness: key.harness,
            harness_session: key.harness_session,
            cwd: key.cwd,
            title: None,
            kept: true,
        })
        .collect();
    core.on(now, Input::Store(ask, StoreAnswer::Records(records)))
        .for_each(drop);

    let mut req = 2;
    bench.measure(
        "session/list of 10,000, cwd filtered (one page)",
        PAGE,
        || {
            req += 1;
            let asked = json!({ "cwd": "/work/project" });
            black_box(
                core.on(now, request(req, "session/list", black_box(asked)))
                    .count(),
            );
        },
    );

    // Two pages that differ in the titles of their 1,000 newest: each read moves those 1,000.
    let moved = |title: &str| {
        let mut moved = page(SESSIONS, 0);
        if let Some(sessions) = moved["sessions"].as_array_mut() {
            for session in sessions.iter_mut().take(1_000) {
                session["title"] = json!(title);
            }
        }
        moved
    };
    let pages = [moved("one"), moved("two")];
    let mut at = 0_usize;
    bench.measure(
        "a whole read of 10,000, 1,000 of them changed and told",
        BURST,
        || {
            at += 1;
            // The watch could not say what changed: the whole list is read again.
            let unknown = Input::Watch(WatchEvent::Names {
                harness: alpha(),
                names: None,
            });
            let (listed, _) = asks(core.on(now, unknown));
            let ask = listed.first().map_or(AskId::new(0), |(_, ask)| *ask);
            let page = pages[at % 2].clone();
            black_box(core.on(now, answer(conn, ask, page)).count());
        },
    );
    bench.finish()
}

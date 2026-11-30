//! The gate and the boundary, with budgets (V7). The gate runs before every gated frame and the
//! `_meta` cut on every message between a client and a harness, so each takes a small share of
//! the 50 µs a client call may cost (`benches/core.rs`): the gate's needs and decisions a tenth
//! of it, a whole refused call through the core the call's budget, the cut of an update a third
//! of it (a turn streams hundreds of updates a second to every watcher), and an MCP server's
//! address a few microseconds. `cargo bench -p localixd-core --bench access` fails when a median
//! is over its budget. Measured on an Apple M5 laptop (2026-11-28, criterion medians): the needs
//! and decisions 151 ns, a refused call through the core 0.50 µs, the cut of a 2 KB update (its
//! copy included) 2.7 µs, two addresses read 0.34 µs.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{Inbound, ReqId};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_contracts::protocol::Target;
use localixd_contracts::time::Now;
use localixd_core::access::boundary::crossing;
use localixd_core::access::{Reach, decision_for, needs_of, reaches_this_machine};
use localixd_core::{Boot, ClientEvent, ConnId, Core, HarnessEntry, Input, Launch};
use serde_json::json;

const GATE: Duration = Duration::from_micros(5);
const CALL: Duration = Duration::from_micros(50);
const CUT: Duration = Duration::from_micros(15);
const ADDRESS: Duration = Duration::from_micros(3);

#[expect(
    clippy::panic,
    reason = "a bench cannot measure a fixture that does not hold"
)]
fn must<T>(value: Option<T>, what: &str) -> T {
    value.unwrap_or_else(|| panic!("the bench's fixture failed: {what}"))
}

fn viewer() -> DeviceGrant {
    DeviceGrant {
        device: must(DeviceId::try_from("tv".to_owned()).ok(), "a device id"),
        name: "tv".to_owned(),
        decisions: Decisions::all(Decision::Deny).with(Capability::SessionsRead, Decision::Allow),
        folders: Some(vec!["/Users/person/code".to_owned()]),
        harnesses: None,
    }
}

fn core() -> Core {
    let id = must(HarnessId::try_from("fake".to_owned()).ok(), "a harness id");
    let summary = HarnessSummary {
        id: id.clone(),
        name: "Fake".to_owned(),
        description: None,
        icon: None,
        state: HarnessStateKind::Ready,
        source: Some(HarnessSource::Config),
    };
    let launch = Launch {
        argv: vec!["fake".to_owned()],
        env: BTreeMap::new(),
    };
    Core::new(Boot {
        version: "0.1.0".to_owned(),
        harnesses: vec![HarnessEntry {
            summary,
            launch: Some(launch),
            sessions_dir: None,
            checked: localixd_core::Checked::default(),
        }],
        default_harness: Some(id),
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

fn request(req: u64, method: &str, params: serde_json::Value) -> Input {
    let frame = Inbound::Request {
        req: ReqId::new(req),
        method: method.to_owned(),
        params,
    };
    Input::from_client(ConnId::new(1), frame)
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let grant = viewer();
    let reach = Reach::default().with_cwd("/Users/person/code/project/../site");
    bench.measure("gate: a session/new's needs and decisions", GATE, || {
        let needs = needs_of(
            Capability::SessionsStart,
            Target::New,
            black_box(&reach),
            None,
            Some("/Users/person/.localixd"),
        );
        let decided = needs.map(|needs| {
            needs
                .iter()
                .map(|need| decision_for(&grant, need, false))
                .find(|decision| *decision != Decision::Allow)
        });
        black_box(decided.ok());
    });

    let now = Now::from_millis(1);
    let mut core = core();
    let opened = Input::Client(ConnId::new(1), ClientEvent::Opened(Box::new(viewer())));
    core.on(now, opened).for_each(drop);
    let init = json!({ "protocolVersion": 2, "capabilities": { "_meta": localixd_contracts::meta::advertisement() }, "info": { "name": "b", "version": "0" } });
    core.on(now, request(1, "initialize", init)).for_each(drop);
    let new = json!({ "cwd": "/Users/person/code/project", "mcpServers": [] });
    let mut req = 1;
    bench.measure(
        "gate: a viewer's session/new refused through the core",
        CALL,
        || {
            req += 1;
            black_box(
                core.on(now, request(req, "session/new", black_box(new.clone())))
                    .count(),
            );
        },
    );

    let update = json!({
        "sessionId": "s-1",
        "update": {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "t-1",
            "status": "completed",
            "content": (0..8).map(|at| json!({
                "type": "content",
                "content": { "type": "text", "text": "x".repeat(200), "_meta": { "vendor/inner": at } },
            })).collect::<Vec<_>>(),
            "rawOutput": { "lines": vec!["a"; 16], "_meta": { "traceparent": "00-1-2-01" } },
            "_meta": { "vendor.example/secret": "x", "ai.localix/kept": 2, "traceparent": "t" },
        },
    });
    bench.measure("boundary: a 2 KB update's _meta cut", CUT, || {
        let mut value = black_box(update.clone());
        crossing(&mut value);
        black_box(value);
    });

    bench.measure("address: an MCP server's URL read", ADDRESS, || {
        black_box(reaches_this_machine(black_box(
            "https://user@mcp.example.com:8443/v1/mcp?x=1",
        )));
        black_box(reaches_this_machine(black_box(
            "http://[::ffff:127.0.0.1]:8080/",
        )));
    });
    bench.finish()
}

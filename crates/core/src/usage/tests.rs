//! What a harness says of a window in its `_meta` while it works moves the board at once, is told
//! to watchers once per change, and arms the window's reset while someone watches.

use std::collections::BTreeMap;

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::frame::{ReqId, ToClient};
use localixd_contracts::ids::HarnessId;
use localixd_contracts::time::Now;
use localixd_contracts::wire::Meta;
use serde_json::json;

use super::{Due, Limits, Named, Resets, ResetsIn, Usage, UsedOf, WindowAt};
use crate::harnesses::{Checked, HarnessEntry, Pool};
use crate::machine::{self, Caller, Machine};
use crate::{ConnId, Effect, World};

const WALL: u64 = 1_764_288_000_000;

fn alpha() -> HarnessId {
    HarnessId::try_from("alpha".to_owned()).unwrap()
}

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn limits() -> Limits {
    let named = |id: &str, label: &str| Named {
        id: id.to_owned().try_into().unwrap(),
        label: label.to_owned(),
    };
    Limits {
        at: path(&["vendor.example/limit"]),
        window: WindowAt::One(path(&["kind"])),
        used: path(&["used"]),
        used_of: UsedOf::One,
        resets: Some(Resets {
            at: path(&["resets"]),
            unit: ResetsIn::Seconds,
        }),
        windows: BTreeMap::from([
            ("short".to_owned(), named("five_hour", "5-hour")),
            ("long".to_owned(), named("weekly", "Weekly")),
        ]),
        ask: None,
    }
}

fn world() -> World {
    let entry = HarnessEntry {
        summary: HarnessSummary {
            id: alpha(),
            name: "alpha".to_owned(),
            description: None,
            icon: None,
            state: HarnessStateKind::Ready,
            source: Some(HarnessSource::Config),
        },
        launch: None,
        sessions_dir: None,
        checked: Checked::default(),
    };
    let mut world = World::new("0".to_owned(), Pool::new(vec![entry], None), 1, WALL);
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
        .peers
        .initialized(ConnId::new(1), crate::Speaks::Extension);
    world
}

fn meta(kind: &str, used: f64, resets: Option<u64>) -> Meta {
    let mut word = json!({ "kind": kind, "used": used });
    if let Some(resets) = resets {
        word["resets"] = json!(resets);
    }
    let mut meta = Meta::new();
    meta.insert("vendor.example/limit".to_owned(), word);
    meta.insert("traceparent".to_owned(), json!("t"));
    meta
}

/// The `(id, usedPercent)` of each window of every `usage/changed` sent, taken.
fn told(world: &mut World) -> Vec<Vec<(String, f64)>> {
    std::mem::take(&mut world.out)
        .into_iter()
        .filter_map(|effect| {
            let Effect::Client(_, ToClient::Notify { params, .. }) = effect else {
                return None;
            };
            let windows = params["usage"][0]["windows"].as_array()?.iter();
            let window = |window: &serde_json::Value| {
                let id = window["id"].as_str().unwrap().to_owned();
                (id, window["usedPercent"].as_f64().unwrap())
            };
            Some(windows.map(window).collect())
        })
        .collect()
}

#[test]
fn what_a_harness_says_of_a_window_while_it_works_moves_it_once_per_change() {
    let mut world = world();
    let mut usage = Usage::new(BTreeMap::from([(alpha(), limits())]));
    let me = Caller {
        conn: ConnId::new(1),
        req: ReqId::new(1),
    };
    usage.call(&mut world, me, super::Call::Watch);
    world.out.clear();
    usage.said(&mut world, &alpha(), &meta("short", 0.42, None));
    assert_eq!(told(&mut world), [vec![("five_hour".to_owned(), 42.0)]]);
    usage.said(&mut world, &alpha(), &meta("long", 0.5, None));
    let both = vec![("five_hour".to_owned(), 42.0), ("weekly".to_owned(), 50.0)];
    assert_eq!(told(&mut world), [both]);
    usage.said(&mut world, &alpha(), &meta("long", 0.5, None));
    assert!(
        told(&mut world).is_empty(),
        "the same word again says nothing new"
    );
    usage.said(&mut world, &alpha(), &meta("other", 0.5, None));
    assert!(
        told(&mut world).is_empty(),
        "a window it does not name is not read"
    );
}

#[test]
fn a_reset_is_armed_while_someone_watches_and_told_when_it_comes() {
    let mut world = world();
    let mut usage = Usage::new(BTreeMap::from([(alpha(), limits())]));
    let me = Caller {
        conn: ConnId::new(1),
        req: ReqId::new(1),
    };
    let resets = WALL / 1_000 + 60;
    usage.said(&mut world, &alpha(), &meta("short", 0.5, Some(resets)));
    assert_eq!(
        world.deadlines.next(),
        None,
        "nobody watches: nothing armed"
    );
    usage.call(&mut world, me, super::Call::Watch);
    assert_eq!(world.deadlines.next(), Some(Now::from_millis(60_000)));
    world.out.clear();
    world.now = Now::from_millis(60_000);
    let due = world.deadlines.take_due(world.now);
    assert_eq!(due, Some(machine::Due::Usage(Due::Reset(0))));
    usage.due(&mut world, Due::Reset(0));
    let sent = std::mem::take(&mut world.out);
    let stale = sent.iter().any(|effect| {
        matches!(effect, Effect::Client(_, ToClient::Notify { params, .. })
            if params["usage"][0]["stale"] == json!(true))
    });
    assert!(stale, "the watcher hears the figure went stale: {sent:?}");
    usage.call(&mut world, me, super::Call::Unwatch);
    let key = machine::Due::Usage(Due::Reset(0));
    assert_eq!(
        world.deadlines.when(&key),
        None,
        "no watcher: nothing armed"
    );
}

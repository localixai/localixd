//! The warm-up's report: told to every client, each without the steps of harnesses its device may
//! not use; answered within the list while it runs or after a step failed, and let go once all
//! ended well.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{
    HarnessesPreparing, PreparingKind, PreparingState, PreparingStep,
};
use localixd_contracts::frame::ReqId;
use localixd_contracts::ids::HarnessId;
use serde_json::json;

use super::{sent, world};
use crate::host::{Call, Host};
use crate::machine::{Caller, Machine};
use crate::{ConnId, World};

fn step(kind: PreparingKind, harness: Option<&str>, state: PreparingState) -> PreparingStep {
    PreparingStep {
        kind,
        harness: harness.map(|id| HarnessId::try_from(id.to_owned()).unwrap()),
        name: None,
        version: None,
        state,
        error: None,
    }
}

fn report(adapter: PreparingState, done: bool) -> HarnessesPreparing {
    HarnessesPreparing {
        steps: vec![
            step(PreparingKind::Registry, None, PreparingState::Done),
            step(PreparingKind::Adapter, Some("a"), adapter),
        ],
        done,
    }
}

fn listed(host: &mut Host, world: &mut World, conn: u64) -> serde_json::Value {
    let from = Caller {
        conn: ConnId::new(conn),
        req: ReqId::new(9),
    };
    host.call(
        world,
        from,
        Call::HarnessesList(serde_json::from_value(json!({})).unwrap()),
    );
    let (_, _, result) = sent(world).pop().unwrap();
    result
}

#[test]
fn every_client_is_told_each_its_own_steps() {
    let mut world = world(vec![]);
    let mut limited = DeviceGrant::owner();
    limited.harnesses = Some(vec![]);
    world.peers.open(ConnId::new(2), limited);
    world
        .peers
        .initialized(ConnId::new(2), crate::Speaks::Extension);
    let mut host = Host::default();
    host.preparing(&mut world, report(PreparingState::Running, false));
    let told = sent(&mut world);
    assert_eq!(told.len(), 2);
    for (conn, method, params) in told {
        assert_eq!(method, "_ai.localix/harnesses/preparing");
        let steps = params["steps"].as_array().unwrap().len();
        assert_eq!(
            steps,
            if conn == ConnId::new(1) { 2 } else { 1 },
            "{conn:?}"
        );
    }
    assert_eq!(
        listed(&mut host, &mut world, 1)["preparing"]["steps"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        listed(&mut host, &mut world, 2)["preparing"]["steps"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_report_is_kept_while_it_runs_or_failed_and_let_go_once_it_ended_well() {
    let mut world = world(vec![]);
    let mut host = Host::default();
    host.preparing(&mut world, report(PreparingState::Failed, true));
    drop(sent(&mut world));
    assert_eq!(
        listed(&mut host, &mut world, 1)["preparing"]["done"],
        json!(true)
    );
    host.preparing(&mut world, report(PreparingState::Done, true));
    drop(sent(&mut world));
    assert_eq!(listed(&mut host, &mut world, 1).get("preparing"), None);
}

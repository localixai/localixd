//! A check of the machine keeps what a harness's `initialize` said of its version, where its
//! command printed none, while it is started the same way: the version is neither lost nor told
//! changed each time the machine is checked.

use localixd_contracts::ext::harnesses::HarnessStateKind;
use serde_json::json;

use super::{ask, entry, id, initialize, started, world};
use crate::effect::Effect;

fn found(world: &crate::World) -> Option<String> {
    let entry = world
        .pool
        .entries
        .iter()
        .find(|entry| entry.summary.id == id("a"));
    entry.and_then(|entry| entry.checked.found.clone())
}

#[test]
fn a_version_said_by_initialize_outlives_a_check_while_the_harness_runs_the_same_way() {
    let mut world = world();
    ask(&mut world, "a").unwrap();
    let effects: Vec<Effect> = std::mem::take(&mut world.out);
    let (conn, init) = started(&effects)[0];
    let info = json!({ "protocolVersion": 2, "info": { "name": "a", "version": "1.2.3" } });
    initialize(&mut world, conn, init, Ok(info));
    assert_eq!(found(&world).as_deref(), Some("1.2.3"));

    let checked = vec![
        entry("a", HarnessStateKind::Ready),
        entry("b", HarnessStateKind::Ready),
    ];
    assert_eq!(world.pool.update(checked), vec![], "nothing changed");
    assert_eq!(found(&world).as_deref(), Some("1.2.3"));

    let mut moved = entry("a", HarnessStateKind::Ready);
    moved.launch.as_mut().unwrap().argv = vec!["/opt/a".to_owned()];
    assert_eq!(world.pool.update(vec![moved]), vec![id("a"), id("b")]);
    assert_eq!(
        found(&world),
        None,
        "started another way, the version is not known"
    );
}

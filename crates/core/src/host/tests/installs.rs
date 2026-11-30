//! The install folders: followed while a client listens, but the daemon's own; a change heard there
//! checks the machine alone, coalesced with a check running.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::HarnessStateKind;
use localixd_contracts::ids::HarnessId;

use super::{asked, entry, found, refresh, world};
use crate::effect::Effect;
use crate::harnesses::Pool;
use crate::host::Host;
use crate::io::WatchCall;
use crate::machine::{self, Machine};
use crate::{ConnId, World};

/// The first client listening: the folders followed, and the check that finds what came while
/// nobody did answered with the harnesses as they are.
fn listened(host: &mut Host, world: &mut World) {
    host.settle(world);
    drop(follows(world));
    let entries = world.pool().entries().to_vec();
    for (_, waiting) in asked(world) {
        drop(found(host, world, waiting, entries.clone()));
    }
}

/// The install folders followed and let go since the last look; every other effect is left for
/// the next look.
fn follows(world: &mut World) -> Vec<(bool, String)> {
    let (watches, kept): (Vec<Effect>, Vec<Effect>) = std::mem::take(&mut world.out)
        .into_iter()
        .partition(|effect| matches!(effect, Effect::Watch(_)));
    world.out = kept;
    watches
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Watch(WatchCall::FollowInstall { place }) => Some((true, place)),
            Effect::Watch(WatchCall::UnfollowInstall { place }) => Some((false, place)),
            Effect::Watch(_)
            | Effect::Client(..)
            | Effect::CloseClient(_)
            | Effect::Spawn(_)
            | Effect::Harness(..)
            | Effect::Stop(_)
            | Effect::Store(..)
            | Effect::Read(..)
            | Effect::Git(..)
            | Effect::Devices(..)
            | Effect::Log(_)
            | Effect::Exit => None,
        })
        .collect()
}

#[test]
fn install_folders_are_followed_while_a_client_listens_but_the_daemons_own() {
    let mut own = entry("own", HarnessStateKind::Ready, "1.0.0");
    own.checked.command = Some("/home/x/.localixd/agents/own/bin/own".to_owned());
    let mut bare = entry("bare", HarnessStateKind::Ready, "1.0.0");
    bare.checked.command = Some("bare".to_owned());
    let entries = vec![entry("a", HarnessStateKind::Ready, "1.0.0"), own, bare];
    let mut world = World::new("0".to_owned(), Pool::new(entries, None), 1, 0);
    let mut host = Host::new(Some("/home/x/.localixd".to_owned()));
    host.settle(&mut world);
    assert_eq!(follows(&mut world), [], "nobody listens yet");
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
        .peers
        .initialized(ConnId::new(1), crate::Speaks::Extension);
    host.settle(&mut world);
    assert_eq!(follows(&mut world), [(true, "/usr/bin".to_owned())]);
    host.settle(&mut world);
    assert_eq!(follows(&mut world), [], "followed once");
}

#[test]
fn a_change_heard_checks_the_machine_alone_and_coalesces_with_a_check_running() {
    let a = || entry("a", HarnessStateKind::Ready, "1.0.0");
    let mut world = world(vec![a()]);
    let mut host = Host::default();
    listened(&mut host, &mut world);
    host.installed("/elsewhere");
    host.settle(&mut world);
    assert_eq!(
        asked(&mut world).len(),
        0,
        "a folder not followed is not heard"
    );

    host.installed("/usr/bin");
    host.settle(&mut world);
    let first = asked(&mut world);
    assert_eq!(
        first
            .iter()
            .map(|(network, _)| *network)
            .collect::<Vec<_>>(),
        [false]
    );
    host.installed("/usr/bin");
    host.installed("/usr/bin");
    host.settle(&mut world);
    refresh(&mut host, &mut world, 1, 1);
    assert_eq!(
        asked(&mut world).len(),
        0,
        "a second check beside the first"
    );

    let (_, first) = first.into_iter().next().unwrap();
    let told = found(&mut host, &mut world, first, vec![a()]);
    assert!(
        told.iter().all(|(_, what, _)| what != "answer 1"),
        "{told:?}"
    );
    let next = asked(&mut world);
    let networks: Vec<bool> = next.iter().map(|(network, _)| *network).collect();
    assert_eq!(
        networks,
        [true],
        "one more, with the network a client asked for"
    );
    let (_, next) = next.into_iter().next().unwrap();
    let told = found(&mut host, &mut world, next, vec![a()]);
    assert!(told.iter().any(|(_, what, _)| what == "answer 1"));
}

#[test]
fn a_harness_that_did_not_start_checks_the_machine_alone_shared_with_a_check_running() {
    let a = || entry("a", HarnessStateKind::Ready, "1.0.0");
    let failed = machine::Event::Pool(crate::harnesses::Event::NotStarted(
        HarnessId::try_from("a".to_owned()).unwrap(),
    ));
    // Nobody listens: nothing is followed, and a failed start checks nothing.
    let mut alone = World::new("0".to_owned(), Pool::new(vec![a()], None), 1, 0);
    let mut host = Host::default();
    host.event(&mut alone, &failed);
    host.settle(&mut alone);
    assert_eq!(asked(&mut alone).len(), 0);

    let mut world = world(vec![a()]);
    let mut host = Host::default();
    listened(&mut host, &mut world);
    host.event(&mut world, &failed);
    host.settle(&mut world);
    let first = asked(&mut world);
    let networks: Vec<bool> = first.iter().map(|(network, _)| *network).collect();
    assert_eq!(networks, [false], "the machine alone");
    host.event(&mut world, &failed);
    host.event(&mut world, &failed);
    host.settle(&mut world);
    assert_eq!(
        asked(&mut world).len(),
        0,
        "a second check beside the first"
    );
    let (_, first) = first.into_iter().next().unwrap();
    drop(found(&mut host, &mut world, first, vec![a()]));
    let next = asked(&mut world);
    let networks: Vec<bool> = next.iter().map(|(network, _)| *network).collect();
    assert_eq!(
        networks,
        [false],
        "the failures meanwhile share one more check"
    );
}

#[test]
fn the_start_checks_the_machine_with_no_client_listening_and_keeps_path() {
    let entries = vec![entry("a", HarnessStateKind::Ready, "1.0.0")];
    let mut world = World::new("0".to_owned(), Pool::new(entries, None), 1, 0);
    let mut host = Host::new(Some("/home/x/.localixd".to_owned()));
    host.started(vec![
        "/opt/bin".to_owned(),
        "relative".to_owned(),
        "/home/x/.localixd/node/bin".to_owned(),
    ]);
    host.settle(&mut world);
    let checks: Vec<bool> = asked(&mut world)
        .iter()
        .map(|(network, _)| *network)
        .collect();
    assert_eq!(checks, [false], "the machine alone, with no client");
    assert_eq!(follows(&mut world), [], "nobody listens yet");
}

#[test]
fn path_folders_are_followed_and_the_first_listener_checks_again() {
    let entries = vec![entry("a", HarnessStateKind::Ready, "1.0.0")];
    let mut world = World::new("0".to_owned(), Pool::new(entries, None), 1, 0);
    let mut host = Host::new(Some("/home/x/.localixd".to_owned()));
    host.started(vec![
        "/opt/bin".to_owned(),
        "/home/x/.localixd/npm/bin".to_owned(),
    ]);
    host.settle(&mut world);
    let (_, first) = asked(&mut world).into_iter().next().unwrap();
    drop(found(
        &mut host,
        &mut world,
        first,
        vec![entry("a", HarnessStateKind::Ready, "1.0.0")],
    ));
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
        .peers
        .initialized(ConnId::new(1), crate::Speaks::Extension);
    host.settle(&mut world);
    assert_eq!(
        follows(&mut world),
        [(true, "/opt/bin".to_owned()), (true, "/usr/bin".to_owned())],
        "the PATH and the install folders, but the daemon's own"
    );
    assert_eq!(asked(&mut world).len(), 1, "the first listener checks once");
    host.settle(&mut world);
    assert_eq!(asked(&mut world).len(), 0);
}

#[test]
fn a_command_installed_in_a_path_folder_checks_the_machine() {
    let mut world = world(vec![entry("a", HarnessStateKind::Ready, "1.0.0")]);
    let mut host = Host::default();
    host.started(vec!["/opt/bin".to_owned()]);
    host.settle(&mut world);
    let (_, first) = asked(&mut world).into_iter().next().unwrap();
    drop(found(
        &mut host,
        &mut world,
        first,
        vec![entry("a", HarnessStateKind::Ready, "1.0.0")],
    ));
    drop(follows(&mut world));
    host.installed("/opt/bin");
    host.settle(&mut world);
    let checks: Vec<bool> = asked(&mut world)
        .iter()
        .map(|(network, _)| *network)
        .collect();
    assert_eq!(checks, [false]);
}

//! A terminal sign-in: the daemon says at a harness's `initialize` that its client runs one, and
//! a terminal method the harness lists is kept with what to run for it, told only to a device
//! that may sign the harness in.

use localixd_contracts::access::{Capability, Decision, Decisions, DeviceGrant};
use localixd_contracts::ext::sign_in::{AuthMethodKind, TerminalSignIn, TerminalVariable};
use localixd_contracts::frame::ToHarness;

use super::*;
use crate::effect::Effect;
use crate::harnesses::for_device;

/// `entry` with an argv of two words and a variable its definition sets.
fn entry_set(name: &str) -> HarnessEntry {
    let mut entry = entry(name);
    entry.launch = Some(Launch {
        argv: vec![format!("/opt/{name}"), "--acp".to_owned()],
        env: BTreeMap::from([("PATH".to_owned(), "/bin".to_owned())]),
    });
    entry.checked.set_env = BTreeMap::from([
        ("AGENT_HOME".to_owned(), "/home/agent".to_owned()),
        ("LOGIN_MODE".to_owned(), "plain".to_owned()),
    ]);
    entry
}

fn world_set() -> World {
    let pool = Pool::new(vec![entry_set("a")], Some(id("a")));
    let mut world = World::new("0".to_owned(), pool, 1, 0);
    world.peers.open(ConnId::new(1), DeviceGrant::owner());
    world
        .peers
        .initialized(ConnId::new(1), crate::Speaks::Extension);
    world
}

#[test]
fn the_daemon_says_it_runs_terminal_sign_ins() {
    let mut world = world_set();
    call(&mut Auth, &mut world, 1, "auth/status", json!({}));
    let request = world.out.iter().find_map(|effect| {
        let Effect::Harness(_, ToHarness::Initialize { request, .. }) = effect else {
            return None;
        };
        Some(request.clone())
    });
    let request = serde_json::to_value(request.unwrap()).unwrap();
    assert_eq!(request["capabilities"]["auth"], json!({ "terminal": {} }));
    assert_eq!(
        request["capabilities"]["elicitation"],
        json!({ "form": {}, "url": {} })
    );
}

#[test]
fn a_terminal_method_is_kept_with_its_command() {
    let mut world = world_set();
    call(&mut Auth, &mut world, 1, "auth/status", json!({}));
    let methods = json!([
        { "type": "agent", "methodId": "browser", "name": "Browser" },
        {
            "type": "terminal",
            "methodId": "cli",
            "name": "In a terminal",
            "args": ["auth", "login"],
            "env": [{ "name": "LOGIN_MODE", "value": "device" }, { "name": "EXTRA", "value": "1" }],
        },
    ]);
    started(&mut world, json!({ "authMethods": methods }));
    let methods = world.pool().auth_methods(&id("a")).unwrap();
    assert_eq!(methods[0].terminal, None);
    assert_eq!(methods[1].kind, AuthMethodKind::Terminal);
    let variable = |name: &str, value: &str| TerminalVariable {
        name: name.to_owned(),
        value: value.to_owned(),
    };
    assert_eq!(
        methods[1].terminal,
        Some(TerminalSignIn {
            command: "/opt/a".to_owned(),
            args: vec!["--acp".into(), "auth".into(), "login".into()],
            // The method's own value wins; the daemon's base environment is not repeated (S3).
            env: vec![
                variable("AGENT_HOME", "/home/agent"),
                variable("EXTRA", "1"),
                variable("LOGIN_MODE", "device"),
            ],
        })
    );
}

#[test]
fn only_a_device_that_may_sign_in_is_told_what_to_run() {
    let mut world = world_set();
    call(&mut Auth, &mut world, 1, "auth/status", json!({}));
    let terminal = json!([{ "type": "terminal", "methodId": "cli", "name": "CLI" }]);
    started(&mut world, json!({ "authMethods": terminal }));
    let entry = &world.pool().entries()[0];
    let mut detail = entry.detail();
    detail.auth_methods = world.pool().auth_methods(&id("a")).map(<[_]>::to_vec);
    let runs = |detail: &localixd_contracts::ext::harnesses::HarnessDetail| {
        detail.auth_methods.as_ref().unwrap()[0].terminal.is_some()
    };
    assert!(runs(&for_device(
        detail.clone(),
        Some(&DeviceGrant::owner())
    )));
    let no_login = DeviceGrant {
        decisions: Decisions::all(Decision::Allow).with(Capability::AgentsLogin, Decision::Deny),
        ..DeviceGrant::owner()
    };
    assert!(!runs(&for_device(detail.clone(), Some(&no_login))));
    assert!(!runs(&for_device(detail, None)));
}

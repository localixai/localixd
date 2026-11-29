//! This machine's devices through the whole core, listed, revoked and invited: the gate asks
//! `devices.manage` of an invite and a revoke, a manager sees every row and any other device its
//! own, a revoke is refused for an unknown device, `local` and the last owner, and a daemon with
//! no keeper says so. Each test's doc says the behaviour it holds.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure"
)]

#[path = "devices/rig.rs"]
mod rig;

use localixd_contracts::access::ACCESS_REFUSED;
use rig::{Daemon, UNTIL, chat, owner, row};
use serde_json::{Value, json};

fn invite() -> Value {
    json!({ "nameplate": "0".repeat(32), "psk": "1".repeat(64), "profile": "chat" })
}

/// "a device that manages devices sees every one, with the profiles an invite may name"
#[test]
fn a_manager_sees_every_device_and_the_profiles() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let listed = daemon
        .call(conn, "_ai.localix/devices/list", json!({}))
        .unwrap();
    assert_eq!(listed, serde_json::to_value(rig::list()).unwrap());
}

/// "any other device sees its own row alone"
#[test]
fn any_other_device_sees_its_own_row() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(chat("phone"));
    let listed = daemon
        .call(conn, "_ai.localix/devices/list", json!({}))
        .unwrap();
    let own = serde_json::to_value(vec![row("phone", "Phone", "chat")]).unwrap();
    assert_eq!(listed["devices"], own);
    assert_eq!(listed["profiles"].as_array().unwrap().len(), 5);
}

/// "a daemon not run by serve keeps no devices: the daemon's error"
#[test]
fn no_keeper_is_the_daemons_error() {
    let mut daemon = Daemon::new(false);
    let conn = daemon.client(owner("local"));
    let error = daemon
        .call(conn, "_ai.localix/devices/list", json!({}))
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32603);
    assert_eq!(
        error.message,
        "Internal error: this daemon keeps no devices: run localixd serve"
    );
    let revoke = json!({ "device": "phone" });
    let error = daemon
        .call(conn, "_ai.localix/devices/revoke", revoke)
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32603);
}

/// "a manager revokes another device through the keeper"
#[test]
fn a_manager_revokes_another_device() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let revoke = json!({ "device": "phone" });
    let answer = daemon.call(conn, "_ai.localix/devices/revoke", revoke);
    assert_eq!(answer.unwrap(), json!({}));
    assert_eq!(
        daemon.keeper.revoked,
        [("phone".to_owned(), "local".to_owned())]
    );
    let logs = daemon.logs("access.revoked");
    let fields: Vec<_> = logs.iter().map(|log| log.fields.clone()).collect();
    assert!(fields.contains(&vec![
        ("device", "phone".to_owned()),
        ("by", "local".to_owned())
    ]));
}

/// "one that does not manage devices is refused, and nothing is revoked"
#[test]
fn a_device_that_does_not_manage_devices_may_not_revoke() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(chat("phone"));
    let revoke = json!({ "device": "web-0a1b2c3d" });
    let error = daemon
        .call(conn, "_ai.localix/devices/revoke", revoke)
        .unwrap_err();
    assert_eq!(i32::from(error.code), ACCESS_REFUSED);
    assert!(daemon.keeper_untouched());
}

/// "the last owner, local and an unknown device stay: the caller's error"
#[test]
fn the_last_owner_local_and_an_unknown_device_stay() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let said = [
        (
            "web-0a1b2c3d",
            "the last owner stays: make another device an owner",
        ),
        ("local", "local is this machine: it cannot be revoked"),
        ("nobody", "no device nobody"),
    ];
    for (device, why) in said {
        let revoke = json!({ "device": device });
        let error = daemon
            .call(conn, "_ai.localix/devices/revoke", revoke)
            .unwrap_err();
        assert_eq!(i32::from(error.code), -32602, "{device}");
        assert_eq!(error.message, format!("Invalid params: {why}"));
    }
    assert!(daemon.keeper_untouched());
}

/// "an owner goes while another owner stays"
#[test]
fn an_owner_goes_while_another_stays() {
    let mut daemon = Daemon::new(true);
    daemon
        .keeper
        .list
        .devices
        .push(row("web-ffff0000", "Firefox", "owner"));
    let conn = daemon.client(owner("local"));
    let first = json!({ "device": "web-0a1b2c3d" });
    daemon
        .call(conn, "_ai.localix/devices/revoke", first)
        .unwrap();
    let last = json!({ "device": "web-ffff0000" });
    let error = daemon
        .call(conn, "_ai.localix/devices/revoke", last)
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
    let gone: Vec<&str> = daemon
        .keeper
        .revoked
        .iter()
        .map(|(device, _)| device.as_str())
        .collect();
    assert_eq!(gone, ["web-0a1b2c3d"]);
}

/// "a device id of the wrong shape is refused before the keeper"
#[test]
fn a_device_id_of_the_wrong_shape_is_refused() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let bad = json!({ "device": "Not An Id" });
    let error = daemon
        .call(conn, "_ai.localix/devices/revoke", bad)
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
}

/// The keeper reads the grants back before it answers: a device that revokes
/// itself is closed, and gets no answer.
#[test]
fn a_device_that_revokes_itself_is_closed_first() {
    let mut daemon = Daemon::new(true);
    daemon
        .keeper
        .list
        .devices
        .push(row("web-ffff0000", "Firefox", "owner"));
    let conn = daemon.client(owner("web-0a1b2c3d"));
    let revoke = json!({ "device": "web-0a1b2c3d" });
    assert!(
        daemon
            .send(conn, "_ai.localix/devices/revoke", revoke)
            .is_none()
    );
    assert!(daemon.closed(conn));
    assert_eq!(daemon.keeper.revoked.len(), 1);
}

/// "a device that manages devices hands the invite to the keeper, which says until when"
#[test]
fn a_manager_hands_the_invite_to_the_keeper() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let answer = daemon.call(conn, "_ai.localix/devices/invite", invite());
    assert_eq!(answer.unwrap(), json!({ "until": UNTIL }));
    let (held, by) = daemon.keeper.invited.first().unwrap();
    assert_eq!(serde_json::to_value(held).unwrap(), invite());
    assert_eq!(by, "local");
    let logs = daemon.logs("access.invited");
    assert_eq!(
        logs.first().unwrap().fields,
        [
            ("device", "local".to_owned()),
            ("profile", "chat".to_owned())
        ]
    );
}

/// "one that does not manage devices is refused, and nothing is held"
#[test]
fn a_device_that_does_not_manage_devices_may_not_invite() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(chat("phone"));
    let error = daemon
        .call(conn, "_ai.localix/devices/invite", invite())
        .unwrap_err();
    assert_eq!(i32::from(error.code), ACCESS_REFUSED);
    assert!(daemon.keeper_untouched());
}

/// "a keeper that refuses (an unknown profile) is the caller's error; no keeper, the daemon's"
#[test]
fn a_keepers_refusal_is_the_callers_and_no_keeper_the_daemons() {
    let mut daemon = Daemon::new(true);
    daemon.keeper.refuse_invites = Some("no profile nope in access.toml".to_owned());
    let conn = daemon.client(owner("local"));
    let mut nope = invite();
    nope["profile"] = json!("nope");
    let error = daemon
        .call(conn, "_ai.localix/devices/invite", nope)
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
    assert_eq!(
        error.message,
        "Invalid params: no profile nope in access.toml"
    );

    let mut alone = Daemon::new(false);
    let conn = alone.client(owner("local"));
    let error = alone
        .call(conn, "_ai.localix/devices/invite", invite())
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32603);
}

/// "a nameplate or key of the wrong shape is refused before the keeper"
#[test]
fn a_nameplate_or_key_of_the_wrong_shape_is_refused() {
    let mut daemon = Daemon::new(true);
    let conn = daemon.client(owner("local"));
    let mut short = invite();
    short["psk"] = json!("ab");
    let error = daemon
        .call(conn, "_ai.localix/devices/invite", short)
        .unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
    assert!(daemon.keeper_untouched());
}

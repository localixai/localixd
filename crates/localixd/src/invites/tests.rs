//! The invites: an invite is taken once whether its pairing succeeds or not, runs
//! out at use against its own moment, names only a profile `access.toml` can grant, and a
//! `link.invite` run out is only removed.

use localixd_config::json::LinkInvite;
use localixd_contracts::ext::devices::{DevicesInviteParams, INVITE_MS};
use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;
use serde_json::json;
use tempfile::TempDir;

use super::{FileInvite, Invites};

const NOW: u64 = 1_764_288_000_000;

fn invite(profile: Option<&str>) -> DevicesInviteParams {
    let mut value = json!({ "nameplate": "0".repeat(32), "psk": "1".repeat(64) });
    if let Some(profile) = profile {
        value["profile"] = json!(profile);
    }
    serde_json::from_value(value).unwrap()
}

fn invites(home: &TempDir) -> Invites {
    Invites::new(home.path().to_path_buf())
}

#[test]
fn an_invite_is_taken_once() {
    let home = TempDir::new().unwrap();
    let mut held = invites(&home);
    let until = held.add(invite(None), &DeviceId::local(), NOW).unwrap();
    assert_eq!(until.unix_millis(), Some(NOW + INVITE_MS));
    let taken = held.take(&"0".repeat(32), NOW + 1).unwrap();
    assert_eq!(taken.profile, "chat");
    assert_eq!(taken.psk, [0x11; 32]);
    assert_eq!(taken.by, DeviceId::local());
    assert!(held.take(&"0".repeat(32), NOW + 2).is_none());
}

#[test]
fn an_invite_runs_out_at_use() {
    let home = TempDir::new().unwrap();
    let mut held = invites(&home);
    held.add(invite(Some("viewer")), &DeviceId::local(), NOW)
        .unwrap();
    assert_eq!(held.size(NOW + INVITE_MS - 1), 1);
    // Taken at its moment, it has run out, and is gone all the same.
    assert!(held.take(&"0".repeat(32), NOW + INVITE_MS).is_none());
    assert_eq!(held.size(NOW), 0);
}

#[test]
fn a_profile_access_does_not_know_is_refused() {
    let home = TempDir::new().unwrap();
    let mut held = invites(&home);
    let refused = held.add(invite(Some("nope")), &DeviceId::local(), NOW);
    assert_eq!(refused.unwrap_err(), "no profile nope in access.toml");
    let toml = "[profiles.nope]\nextends = \"chat\"\n";
    std::fs::write(home.path().join("access.toml"), toml).unwrap();
    assert!(
        held.add(invite(Some("nope")), &DeviceId::local(), NOW)
            .is_ok()
    );
}

fn file(until: u64) -> String {
    let until = Timestamp::from_unix_millis(until).unwrap();
    LinkInvite {
        invite: invite(None),
        until,
    }
    .print()
    .unwrap()
}

#[test]
fn a_file_invite_still_good_is_held_and_one_run_out_only_removed() {
    let home = TempDir::new().unwrap();
    let mut held = invites(&home);
    assert_eq!(held.take_file(&file(NOW), NOW), FileInvite::Expired);
    assert_eq!(held.size(NOW), 0);
    assert_eq!(held.take_file("not json", NOW), FileInvite::Unreadable);
    assert_eq!(held.take_file(&file(NOW + 60_000), NOW), FileInvite::Taken);
    let taken = held.take(&"0".repeat(32), NOW + 1).unwrap();
    assert_eq!(taken.until, NOW + 60_000);
    assert_eq!(FileInvite::Taken.to_string(), "taken");
}

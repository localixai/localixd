//! The devices' files: a browser's id and its clashes, a key already held, revokes and their
//! counts, the list's rows and order, and what access says of a browser's key.

use std::collections::BTreeMap;
use std::path::Path;

use localixd_contracts::ids::DeviceId;
use localixd_contracts::time::Timestamp;
use tempfile::TempDir;

use super::change::add_browser_at;
use super::*;

const KEY: [u8; 32] = [7; 32];
const OTHER: [u8; 32] = [9; 32];

fn at(text: &str) -> Timestamp {
    Timestamp::try_from(text.to_owned()).unwrap()
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join(name)).unwrap_or_default()
}

fn browser(home: &Path, key: &[u8; 32], profile: &str) -> Result<DeviceId, DevicesError> {
    add_browser_at(
        home,
        key,
        "Chrome on Mac",
        profile,
        at("2026-11-28T10:00:00.000Z"),
    )
}

fn env() -> BTreeMap<String, String> {
    BTreeMap::from([("HOME".to_owned(), "/nonexistent/person".to_owned())])
}

#[test]
fn a_browser_is_web_and_eight_hex_of_its_keys_hash() {
    let home = TempDir::new().unwrap();
    let id = browser(home.path(), &KEY, "chat").unwrap();
    let hash = hex::key_hash(&KEY);
    assert_eq!(id.as_str(), format!("web-{}", hash.get(..8).unwrap()));
    let access = read(home.path(), ACCESS_FILE);
    assert!(access.contains(&format!("[devices.{id}]")), "{access}");
    assert!(access.contains("profile = \"chat\""), "{access}");
    let file = DevicesFile::parse(&read(home.path(), DEVICES_FILE)).unwrap();
    let held = file.keys.values().next().unwrap();
    assert_eq!(held.device, id);
    assert_eq!(held.public.as_str(), hex::encode(&KEY));
}

#[test]
fn a_clash_takes_one_more_character() {
    let home = TempDir::new().unwrap();
    let hash = hex::key_hash(&KEY);
    let taken = format!(
        "# the person's note\n[devices.web-{}]\nprofile = \"viewer\"\n",
        hash.get(..8).unwrap()
    );
    std::fs::write(home.path().join(ACCESS_FILE), &taken).unwrap();
    let id = browser(home.path(), &KEY, "chat").unwrap();
    assert_eq!(id.as_str(), format!("web-{}", hash.get(..9).unwrap()));
    let access = read(home.path(), ACCESS_FILE);
    assert!(access.starts_with("# the person's note\n"), "{access}");
}

#[test]
fn a_key_already_held_keeps_its_device() {
    let home = TempDir::new().unwrap();
    let first = browser(home.path(), &KEY, "chat").unwrap();
    let access = read(home.path(), ACCESS_FILE);
    let again = browser(home.path(), &KEY, "owner").unwrap();
    assert_eq!(first, again);
    assert_eq!(read(home.path(), ACCESS_FILE), access);
}

#[test]
fn a_profile_access_does_not_know_is_refused() {
    let home = TempDir::new().unwrap();
    let error = browser(home.path(), &KEY, "nope").unwrap_err();
    assert_eq!(
        error.to_string(),
        "no profile nope; one of owner, full, chat, approver, viewer"
    );
    assert_eq!(read(home.path(), DEVICES_FILE), "");
}

#[test]
fn a_revoke_counts_tokens_and_keys_and_takes_the_entry() {
    let home = TempDir::new().unwrap();
    let id = browser(home.path(), &KEY, "chat").unwrap();
    let mut file = DevicesFile::parse(&read(home.path(), DEVICES_FILE)).unwrap();
    let token = serde_json::json!({ "device": id, "created": "2026-11-28T09:00:00.000Z" });
    file.tokens.insert(
        serde_json::from_value(serde_json::json!("ab".repeat(32))).unwrap(),
        serde_json::from_value(token).unwrap(),
    );
    write_devices(home.path(), &file).unwrap();
    assert_eq!(revoke_device(home.path(), &id).unwrap(), 2);
    assert!(!read(home.path(), ACCESS_FILE).contains(id.as_str()));
    let file = DevicesFile::parse(&read(home.path(), DEVICES_FILE)).unwrap();
    assert!(file.tokens.is_empty() && file.keys.is_empty());
    let again = revoke_device(home.path(), &id).unwrap_err();
    assert_eq!(again.to_string(), format!("no device {id}"));
    let local = revoke_device(home.path(), &DeviceId::local()).unwrap_err();
    assert_eq!(
        local.to_string(),
        "local is this machine; narrow it with devices set or deny, it cannot go"
    );
}

#[test]
fn a_device_listed_with_nothing_paired_is_revoked_with_none() {
    let home = TempDir::new().unwrap();
    std::fs::write(
        home.path().join(ACCESS_FILE),
        "[devices.phone]\nprofile = \"chat\"\n",
    )
    .unwrap();
    let phone = DeviceId::try_from("phone".to_owned()).unwrap();
    assert_eq!(revoke_device(home.path(), &phone).unwrap(), 0);
    assert!(!read(home.path(), ACCESS_FILE).contains("phone"));
}

#[test]
fn the_list_is_local_first_then_the_files_devices() {
    let home = TempDir::new().unwrap();
    let toml = "[devices.phone]\nprofile = \"chat\"\nname = \"Phone\"\nexpires = \"2027-01-01\"\n";
    std::fs::write(home.path().join(ACCESS_FILE), toml).unwrap();
    let web = browser(home.path(), &KEY, "owner").unwrap();
    let list = list_devices(home.path()).unwrap();
    let ids: Vec<&str> = list.devices.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["local", "phone", web.as_str()]);
    let local = &list.devices[0];
    assert_eq!(
        (local.name.as_str(), local.profile.as_str()),
        ("This machine", "owner")
    );
    assert!(local.fingerprint.is_none() && local.created.is_none());
    let phone = &list.devices[1];
    assert_eq!(phone.expires.as_ref().unwrap().as_str(), "2027-01-01");
    let browser_row = &list.devices[2];
    let print = browser_row.fingerprint.as_deref().unwrap();
    assert_eq!(print.len(), 19, "{print}");
    assert_eq!(
        browser_row.created.as_ref().unwrap().as_str(),
        "2026-11-28T10:00:00.000Z"
    );
    assert!(list.devices.iter().all(|row| row.last_seen.is_none()));
    let profiles: Vec<&str> = list
        .profiles
        .iter()
        .map(localixd_contracts::wire::NonEmpty::as_str)
        .collect();
    assert_eq!(profiles, ["owner", "full", "chat", "approver", "viewer"]);
}

#[test]
fn the_view_names_a_paired_key_and_refuses_the_rest() {
    let home = TempDir::new().unwrap();
    let web = browser(home.path(), &KEY, "chat").unwrap();
    let view = read_view(home.path(), &env()).unwrap();
    assert_eq!(view.grants[0].device, DeviceId::local());
    assert_eq!(view.device_of(&KEY).unwrap().device, web);
    assert_eq!(view.device_of(&OTHER), Err(KeyRefusal::UnknownKey));
    // Its entry gone by hand, the key still held: revoked.
    std::fs::write(home.path().join(ACCESS_FILE), "").unwrap();
    let view = read_view(home.path(), &env()).unwrap();
    assert_eq!(view.device_of(&KEY), Err(KeyRefusal::Revoked));
}

#[test]
fn an_expired_device_is_not_let_in() {
    let home = TempDir::new().unwrap();
    let toml = "[devices.old]\nprofile = \"chat\"\nexpires = \"2020-01-01\"\n\n[devices.phone]\nprofile = \"chat\"\n";
    std::fs::write(home.path().join(ACCESS_FILE), toml).unwrap();
    let grants = crate::access::AccessFile::read(home.path(), &env())
        .unwrap()
        .grants();
    let ids: Vec<&str> = grants.iter().map(|grant| grant.device.as_str()).collect();
    assert_eq!(ids, ["local", "phone"]);
}

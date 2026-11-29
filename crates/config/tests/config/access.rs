//! Editing `access.toml`: the daemon's edits keep the person's text.

use localixd_config::access::{AccessConfig, Device};
use localixd_contracts::access::Capability;
use localixd_contracts::ids::DeviceId;

const HAND_WRITTEN: &str = r#"# What my devices may do.
[defaults]
pairing_profile = "chat"

[devices.phone] # the one in my pocket
name = "Phone"
profile = "chat"
allow = [
  "sessions.configure", # models too
]
folders = ["~/code"]

# The tablet stays read-only.
[devices.tablet]
profile = "viewer"
"#;

fn id(text: &str) -> DeviceId {
    DeviceId::try_from(text.to_owned()).unwrap()
}

fn device(value: serde_json::Value) -> Device {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_changed_key_keeps_its_place_and_the_comments_and_other_devices_stay() {
    let next = AccessConfig::edit(HAND_WRITTEN, |config| {
        if let Some(phone) = config.devices.get_mut(&id("phone")) {
            phone.allow = Some(vec![
                Capability::SessionsConfigure,
                Capability::SessionsDelete,
            ]);
        }
    })
    .unwrap();
    assert!(!next.rewritten);
    let text = &next.text;
    assert!(text.contains("# What my devices may do."));
    assert!(text.contains("[devices.phone] # the one in my pocket"));
    assert!(
        text.contains(r#"allow = ["sessions.configure", "sessions.delete"]"#),
        "{text}"
    );
    assert!(text.contains("# The tablet stays read-only."));
    assert!(text.find("allow =").unwrap() < text.find("folders =").unwrap());
    let read = AccessConfig::parse(text).unwrap();
    let allow = read.devices[&id("phone")].allow.clone().unwrap();
    assert_eq!(
        allow,
        [Capability::SessionsConfigure, Capability::SessionsDelete]
    );
}

#[test]
fn a_new_key_goes_after_the_table_a_new_device_at_the_end_a_removed_one_leaves() {
    let next = AccessConfig::edit(HAND_WRITTEN, |config| {
        if let Some(tablet) = config.devices.get_mut(&id("tablet")) {
            tablet.expires = Some("2027-01-01".to_owned().try_into().unwrap());
        }
        let laptop = device(serde_json::json!({ "profile": "full", "name": "Work laptop" }));
        config.devices.insert(id("laptop"), laptop);
        config.devices.remove(&id("phone"));
    })
    .unwrap();
    assert!(!next.rewritten);
    assert!(!next.text.contains("[devices.phone]"));
    assert!(next.text.contains("# The tablet stays read-only."));
    let read = AccessConfig::parse(&next.text).unwrap();
    let want = [
        (
            id("laptop"),
            device(serde_json::json!({ "profile": "full", "name": "Work laptop" })),
        ),
        (
            id("tablet"),
            device(serde_json::json!({ "profile": "viewer", "expires": "2027-01-01" })),
        ),
    ];
    assert_eq!(read.devices, want.into_iter().collect());
}

/// A layout an edit line by line cannot place (an inline table) is not written afresh with its
/// layout lost: the edit places the change in the inline table itself, and the file says the same.
#[test]
fn a_layout_the_line_edits_could_not_place_is_edited_in_place_saying_the_same() {
    let inline = "devices = { phone = { profile = \"chat\" } }\n";
    let next = AccessConfig::edit(inline, |config| {
        if let Some(phone) = config.devices.get_mut(&id("phone")) {
            phone.deny = Some(vec![Capability::FsBrowse]);
        }
    })
    .unwrap();
    assert!(!next.rewritten, "{}", next.text);
    assert!(
        next.text.starts_with("devices = { phone = {"),
        "{}",
        next.text
    );
    let phone = &AccessConfig::parse(&next.text).unwrap().devices[&id("phone")];
    assert_eq!(
        phone,
        &device(serde_json::json!({ "profile": "chat", "deny": ["fs.browse"] }))
    );
    let afresh = AccessConfig::parse(&next.config.print().unwrap()).unwrap();
    assert_eq!(afresh, next.config, "written afresh, it says the same too");
}

/// A change that breaks the schema cannot be written: an id that is not one is refused where it is
/// made.
#[test]
fn a_change_that_breaks_the_schema_cannot_be_made() {
    assert!(DeviceId::try_from("Not An Id".to_owned()).is_err());
    assert!(AccessConfig::edit("[devices.phone]\nprofile = \"Chat\"\n", |_| ()).is_err());
}

#[test]
fn an_edit_that_changes_nothing_leaves_every_byte() {
    let next = AccessConfig::edit(HAND_WRITTEN, |_| ()).unwrap();
    assert_eq!(next.text, HAND_WRITTEN);
}

#[test]
fn defaults_and_profiles_are_edited_in_place_too() {
    let next = AccessConfig::edit(HAND_WRITTEN, |config| {
        if let Some(defaults) = config.defaults.as_mut() {
            defaults.ask_timeout_seconds = Some(90.0_f64.try_into().unwrap());
        }
        let profile =
            serde_json::from_value(serde_json::json!({ "extends": "chat", "deny": ["git.write"] }));
        config
            .profiles
            .insert("careful".to_owned().try_into().unwrap(), profile.unwrap());
    })
    .unwrap();
    assert!(!next.rewritten);
    assert!(next.text.starts_with("# What my devices may do.\n[defaults]\npairing_profile = \"chat\"\nask_timeout_seconds = 90\n"), "{}", next.text);
    assert!(
        next.text
            .contains("[profiles.careful]\nextends = \"chat\"\ndeny = [\"git.write\"]\n"),
        "{}",
        next.text
    );
}

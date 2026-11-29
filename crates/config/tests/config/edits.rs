//! Properties of the TOML files the daemon edits (V1): what a file written afresh says reads back
//! the same, an edit says exactly what was meant, keeps every byte of every table it did not
//! touch with the person's comments, and an edit that changes nothing changes no byte.

use localixd_config::access::{AccessConfig, Device};
use localixd_config::daemon::{DaemonSettings, Link};
use localixd_contracts::ids::DeviceId;
use proptest::prelude::*;
use serde_json::{Value, json};

use super::properties::seeded;

const IDS: [&str; 5] = ["phone", "tablet", "laptop", "web-1a", "ci_2"];

fn device() -> impl Strategy<Value = Value> {
    let capabilities = prop::sample::subsequence(
        vec!["sessions.read", "fs.browse", "git.write", "usage.read"],
        0..3,
    );
    (
        prop::option::of(prop::sample::select(vec!["Phone", "Work laptop", "模型 é"])),
        prop::sample::select(vec!["chat", "viewer", "full", "my-own"]),
        prop::option::of(capabilities.clone()),
        prop::option::of(capabilities),
        prop::option::of(prop::sample::subsequence(
            vec!["~/code", "/srv/x", "/a \"b\""],
            1..3,
        )),
        prop::option::of(prop::sample::select(vec!["2027-01-01", "2024-02-29"])),
    )
        .prop_map(|(name, profile, allow, deny, folders, expires)| {
            let mut device = json!({ "profile": profile });
            for (key, value) in [
                ("name", json!(name)),
                ("allow", json!(allow)),
                ("deny", json!(deny)),
                ("folders", json!(folders)),
                ("expires", json!(expires)),
            ] {
                if !value.is_null() {
                    device[key] = value;
                }
            }
            device
        })
}

fn devices() -> impl Strategy<Value = Vec<(&'static str, Value)>> {
    prop::sample::subsequence(IDS.to_vec(), 0..=IDS.len()).prop_flat_map(|ids| {
        ids.into_iter()
            .map(|id| (Just(id), device()))
            .collect::<Vec<_>>()
    })
}

fn config(devices: &[(&str, Value)], timeout: Option<u16>) -> AccessConfig {
    let mut value = json!({ "devices": devices.iter().map(|(id, d)| ((*id).to_owned(), d.clone())).collect::<serde_json::Map<_, _>>() });
    if let Some(seconds) = timeout {
        value["defaults"] = json!({ "pairing_profile": "chat", "ask_timeout_seconds": seconds });
    }
    serde_json::from_value(value).unwrap()
}

/// A file as a person writes it: a comment above each device and after each key, blank lines.
fn hand_written(devices: &[(&str, Value)]) -> (String, Vec<String>) {
    let mut blocks = Vec::with_capacity(devices.len());
    for (id, device) in devices {
        let mut lines = vec![
            format!("# {id}, by hand"),
            format!("[devices.{id}]   # mine"),
        ];
        for (key, value) in device.as_object().unwrap() {
            let written = toml::Value::try_from(value).unwrap();
            lines.push(format!("{key} = {written} # {key}"));
        }
        blocks.push(lines.join("\n"));
    }
    (format!("# my devices\n\n{}\n", blocks.join("\n\n")), blocks)
}

fn id(text: &str) -> DeviceId {
    DeviceId::try_from(text.to_owned()).unwrap()
}

proptest! {
    #![proptest_config(seeded(512))]

    #[test]
    fn a_file_written_afresh_reads_back_as_what_it_says(devices in devices(), timeout in prop::option::of(5..=3600_u16)) {
        let config = config(&devices, timeout);
        prop_assert_eq!(AccessConfig::parse(&config.print().unwrap()).unwrap(), config);
    }

    #[test]
    fn an_edit_that_changes_nothing_changes_no_byte(devices in devices()) {
        let (text, _) = hand_written(&devices);
        let edited = AccessConfig::edit(&text, |_| ()).unwrap();
        prop_assert_eq!(edited.text, text);
    }

    /// One device changed, added or removed: the file says exactly what was meant, was not
    /// written afresh, and every other device's block is in it byte for byte.
    #[test]
    fn an_edit_keeps_every_table_it_did_not_touch(
        devices in devices(),
        target in any::<prop::sample::Index>(),
        replacement in device(),
        op in 0..3_u8,
    ) {
        let (text, blocks) = hand_written(&devices);
        let all: Vec<&str> = IDS.to_vec();
        let touched = *target.get(&all);
        let edited = AccessConfig::edit(&text, |config| {
            let new: Device = serde_json::from_value(replacement.clone()).unwrap();
            match op {
                0 => { config.devices.remove(&id(touched)); }
                1 => { config.devices.insert(id(touched), new); }
                _ => {
                    if let Some(device) = config.devices.get_mut(&id(touched)) {
                        device.name = new.name;
                        device.allow = new.allow;
                    }
                }
            }
        })
        .unwrap();
        prop_assert!(!edited.rewritten, "written afresh:\n{}", edited.text);
        prop_assert_eq!(&AccessConfig::parse(&edited.text).unwrap(), &edited.config);
        prop_assert!(edited.text.starts_with("# my devices\n"));
        for ((each, _), block) in devices.iter().zip(&blocks) {
            if *each != touched {
                prop_assert!(edited.text.contains(block.as_str()), "{each} lost:\n{block}\nin:\n{}", edited.text);
            }
        }
    }

    /// The link set or taken out: `[listen]` and its comments are kept byte for byte.
    #[test]
    fn setting_the_link_keeps_the_rest_of_daemon_toml(
        tcp in prop::option::of(prop::sample::select(vec!["127.0.0.1:7787", "[::1]:9", "localhost:1"])),
        had in prop::option::of(prop::sample::select(vec!["wss://a.example/l", "ws://127.0.0.1:9/l"])),
        now in prop::option::of(prop::sample::select(vec!["wss://b.example/daemon/link", "ws://localhost/l"])),
    ) {
        let mut listen = "# where serve listens\n[listen]\nsocket = true # the socket\n".to_owned();
        if let Some(tcp) = tcp {
            listen = format!("{listen}tcp = \"{tcp}\" # the browser\n");
        }
        let text = match had {
            Some(url) => format!("{listen}\n[link] # out\nurl = \"{url}\"\n"),
            None => listen.clone(),
        };
        let link = now.map(|url| Link { url: url.try_into().unwrap() });
        let edited = DaemonSettings::edit_link(&text, link.as_ref()).unwrap();
        prop_assert!(!edited.rewritten);
        prop_assert!(edited.text.starts_with(&listen), "{}", edited.text);
        prop_assert_eq!(DaemonSettings::parse(&edited.text).unwrap().link, link);
        let afresh = DaemonSettings::parse(&edited.config.print().unwrap()).unwrap();
        prop_assert_eq!(afresh, edited.config);
    }
}

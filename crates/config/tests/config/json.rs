//! The JSON files of the daemon's home: the installed harnesses (the file's text; its mode and
//! atomic write are `localixd-fs`'s), and `devices.json` and `link.invite` in their format.

use localixd_config::ConfigError;
use localixd_config::json::{DevicesFile, Installed, LinkInvite, TakenInvite};
use serde_json::json;

use super::support::def;

fn added() -> serde_json::Value {
    json!({
        "id": "example-agent",
        "name": "Example Agent",
        "argv": ["npx", "-y", "example-agent@1.2.3"],
        "requires": [{ "command": "npx" }],
    })
}

#[test]
fn is_empty_when_there_is_none() {
    assert_eq!(Installed::default().definitions(), []);
    assert_eq!(Installed::parse("[]").unwrap(), Installed::default());
}

#[test]
fn round_trips_written_whole() {
    let installed = Installed::new(vec![def(added())]).unwrap();
    let text = installed.print().unwrap();
    assert!(text.ends_with("]\n"));
    assert_eq!(Installed::parse(&text).unwrap(), installed);
    assert_eq!(Installed::default().print().unwrap(), "[]\n");
}

#[test]
fn says_which_file_is_damaged_and_refuses_a_definition_that_is_not_one() {
    assert!(matches!(
        Installed::parse("{ not json"),
        Err(ConfigError::Json(_))
    ));
    let mut relative = added();
    relative["argv"] = json!(["./relative"]);
    let error = Installed::parse(&json!([relative]).to_string()).unwrap_err();
    assert!(error.to_string().contains("argv[0]"), "{error}");
    let mut shell = added();
    shell["shell"] = json!("sh -c x");
    assert!(Installed::parse(&json!([shell]).to_string()).is_err());
}

#[test]
fn refuses_the_same_id_twice() {
    let error = Installed::new(vec![def(added()), def(added())]).unwrap_err();
    assert!(error.to_string().contains("twice"), "{error}");
    assert!(Installed::parse(&json!([added(), added()]).to_string()).is_err());
}

const HASH: &str = "aa00000000000000000000000000000000000000000000000000000000000001";

#[test]
fn devices_json_reads_version_two_and_writes_its_format() {
    let text = json!({
        "version": 2,
        "tokens": { HASH: { "device": "laptop", "created": "2026-11-28T10:00:00.000Z" } },
        "keys": { HASH: {
            "device": "web-1a2b",
            "public": HASH,
            "name": "Safari on iPhone",
            "created": "2026-11-28T10:00:00.000Z",
        } },
    });
    let file = DevicesFile::parse(&text.to_string()).unwrap();
    let written = file.print().unwrap();
    assert_eq!(
        written,
        format!("{}\n", serde_json::to_string_pretty(&text).unwrap())
    );
    assert_eq!(
        DevicesFile::default().print().unwrap(),
        "{\n  \"version\": 2,\n  \"tokens\": {},\n  \"keys\": {}\n}\n"
    );
    for broken in [
        json!({ "version": 1, "tokens": {}, "keys": {} }),
        json!({ "version": 2, "tokens": { "AB": { "device": "x", "created": "2026-11-28T10:00:00Z" } }, "keys": {} }),
        json!({ "version": 2, "tokens": {}, "keys": {}, "more": 1 }),
        json!({ "version": 2, "tokens": { HASH: { "device": "x", "created": "yesterday" } }, "keys": {} }),
    ] {
        assert!(DevicesFile::parse(&broken.to_string()).is_err(), "{broken}");
    }
}

#[test]
fn a_taken_invite_reads_or_is_unreadable() {
    let invite = json!({
        "nameplate": "0123456789abcdef0123456789abcdef",
        "psk": HASH,
        "profile": "chat",
        "until": "2026-11-28T10:10:00.000Z",
        "extra": "dropped, as zod's object drops it",
    });
    let TakenInvite::Invite(taken) = LinkInvite::take(&invite.to_string()) else {
        panic!("not read");
    };
    let line = taken.print().unwrap();
    assert!(!line.contains("extra") && line.ends_with("}\n") && !line.contains("\n "));
    assert!(matches!(LinkInvite::take(&line), TakenInvite::Invite(again) if again == taken));
    assert_eq!(LinkInvite::take("{ not json"), TakenInvite::Unreadable);
    assert_eq!(
        LinkInvite::take(&json!({ "nameplate": "00" }).to_string()),
        TakenInvite::Unreadable
    );
}

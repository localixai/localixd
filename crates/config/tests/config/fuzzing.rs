//! What each fuzz target holds of its parser (V5), one function per target, shared by the
//! targets in `fuzz/fuzz_targets/config_*.rs` (which take this file by path) and by `seeds`,
//! which runs them on stable over the corpora and over random text. Whatever the bytes: nothing
//! panics, a file that reads writes back to text that reads the same, and an edit says what was
//! meant.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a property's failure is a panic, which the fuzzer catches"
)]

use localixd_config::access::AccessConfig;
use localixd_config::daemon::{DaemonSettings, Link};
use localixd_config::harnesses::{Entry, UserConfig};
use localixd_config::icon::{ICON_MAX_BYTES, check_icon};
use localixd_config::json::{DevicesFile, Installed, LinkInvite, TakenInvite};
use localixd_config::merge::{Sources, merge_sourced};
use localixd_harness::definition::HarnessDefinition;

fn text(data: &[u8]) -> Option<&str> {
    std::str::from_utf8(data).ok()
}

/// `harnesses.toml`: an entry that reads writes back as itself, and any file merges or says why.
pub(crate) fn harnesses_toml(data: &[u8]) {
    let Some(config) = text(data).and_then(|text| UserConfig::parse(text).ok()) else {
        return;
    };
    for entry in config.entries() {
        if let Entry::Define(definition) = entry {
            let json = serde_json::to_value(&**definition).unwrap();
            let back: HarnessDefinition = serde_json::from_value(json).unwrap();
            assert_eq!(&back, &**definition, "a definition reads back as itself");
        }
    }
    let sources = Sources {
        config: &config,
        installed: &[],
        detected: &[],
    };
    if let Ok(merged) = merge_sourced(sources) {
        let mut ids: Vec<_> = merged.iter().map(|each| &each.definition.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), merged.len(), "each id once");
    }
}

/// `access.toml`: written afresh it reads the same; an edit of nothing leaves every byte; an
/// edit that removes every device says exactly that.
pub(crate) fn access_toml(data: &[u8]) {
    let Some(text) = text(data) else {
        return;
    };
    let Ok(config) = AccessConfig::parse(text) else {
        return;
    };
    assert_eq!(
        AccessConfig::parse(&config.print().unwrap()).unwrap(),
        config
    );
    let same = AccessConfig::edit(text, |_| ()).unwrap();
    assert_eq!(same.text, text, "an edit of nothing changes no byte");
    let emptied = AccessConfig::edit(text, |config| config.devices.clear()).unwrap();
    let read = AccessConfig::parse(&emptied.text).unwrap();
    assert_eq!(read, emptied.config, "an edit says what was meant");
    assert!(read.devices.is_empty());
}

/// `daemon.toml`: written afresh it reads the same; the link set or taken out says exactly that.
pub(crate) fn daemon_toml(data: &[u8]) {
    let Some(text) = text(data) else {
        return;
    };
    // The URL parser alone, on the whole input: it never panics.
    let _parsed = localixd_harness::url::parse(text);
    let Ok(settings) = DaemonSettings::parse(text) else {
        return;
    };
    assert_eq!(
        DaemonSettings::parse(&settings.print().unwrap()).unwrap(),
        settings
    );
    let link = Link {
        url: "wss://remote.example.com/daemon/link".try_into().unwrap(),
    };
    for want in [None, Some(&link)] {
        let edited = DaemonSettings::edit_link(text, want).unwrap();
        let read = DaemonSettings::parse(&edited.text).unwrap();
        assert_eq!(read, edited.config);
        assert_eq!(read.link.as_ref(), want);
        assert_eq!(read.listen, settings.listen, "the rest is kept");
    }
}

/// `devices.json`: what reads writes back to text that reads the same.
pub(crate) fn devices_json(data: &[u8]) {
    if let Some(file) = text(data).and_then(|text| DevicesFile::parse(text).ok()) {
        assert_eq!(DevicesFile::parse(&file.print().unwrap()).unwrap(), file);
    }
}

/// `harnesses.installed.json`: what reads writes back to text that reads the same.
pub(crate) fn installed_json(data: &[u8]) {
    if let Some(file) = text(data).and_then(|text| Installed::parse(text).ok()) {
        assert_eq!(Installed::parse(&file.print().unwrap()).unwrap(), file);
    }
}

/// `link.invite`: an invite that reads writes back to one that reads the same.
pub(crate) fn link_invite(data: &[u8]) {
    if let Some(TakenInvite::Invite(invite)) = text(data).map(LinkInvite::take) {
        let again = LinkInvite::take(&invite.print().unwrap());
        assert_eq!(again, TakenInvite::Invite(invite));
    }
}

/// A harness icon: checked without a panic, and one that passes fits.
pub(crate) fn harness_icon(data: &[u8]) {
    if let Some(icon) = text(data)
        && check_icon(icon).is_ok()
    {
        assert!(icon.len() <= ICON_MAX_BYTES);
        assert!(
            icon.trim_start().len() >= 5,
            "an icon that passes holds <svg"
        );
    }
}

/// What a target holds of any bytes.
pub(crate) type Property = fn(&[u8]);

/// Every target by its name, as `fuzz/corpus/<name>` holds its seeds.
pub(crate) const TARGETS: [(&str, Property); 7] = [
    ("config_harnesses", harnesses_toml),
    ("config_access", access_toml),
    ("config_daemon", daemon_toml),
    ("config_devices", devices_json),
    ("config_installed", installed_json),
    ("config_invite", link_invite),
    ("config_icon", harness_icon),
];

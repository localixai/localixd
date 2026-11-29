//! What a device may do: the grant `access.toml` gives a device, case by case (the folders' real
//! paths are the caller's `real`, so the case that reads links reads them here with the system).

use localixd_config::access::{AccessConfig, BuiltIn, absolute_folder};
use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant};
use localixd_contracts::ids::{DeviceId, HarnessId};
use localixd_contracts::time::Date;

const HOME: &str = "/home/me";

fn home(folder: &str) -> String {
    absolute_folder(folder, HOME)
}

fn id(text: &str) -> DeviceId {
    DeviceId::try_from(text.to_owned()).unwrap()
}

fn day(text: &str) -> Date {
    Date::try_from(text.to_owned()).unwrap()
}

fn grant(text: &str, device: &str) -> Option<DeviceGrant> {
    AccessConfig::parse(text)
        .unwrap()
        .grant_for(&id(device), &day("2026-11-22"), &home)
}

fn known(text: &str, device: &str) -> DeviceGrant {
    grant(text, device).unwrap_or_else(|| panic!("no grant for {device}"))
}

fn folder(path: &str) -> AskTarget {
    AskTarget {
        folder: Some(path.to_owned()),
        harness: None,
    }
}

fn harness(name: &str) -> AskTarget {
    AskTarget {
        folder: None,
        harness: Some(HarnessId::try_from(name.to_owned()).unwrap()),
    }
}

#[test]
fn a_built_in_profile_allows_its_capabilities_and_refuses_the_rest() {
    let grant = known("[devices.phone]\nprofile = \"chat\"\n", "phone");
    assert_eq!(
        grant.decisions.of(Capability::SessionsPrompt),
        Decision::Allow
    );
    assert_eq!(grant.decisions.of(Capability::McpLocal), Decision::Deny);
    assert_eq!(
        grant.decisions.of(Capability::DevicesManage),
        Decision::Deny
    );
}

#[test]
fn deny_wins_over_ask_and_ask_over_allow_wherever_each_is_said() {
    let text = "[profiles.mine]\nextends = \"full\"\nask = [\"sessions.delete\"]\n\n\
                [devices.tab]\nprofile = \"mine\"\ndeny = [\"sessions.delete\"]\n\
                ask = [\"sessions.prompt\"]\n";
    let grant = known(text, "tab");
    assert_eq!(
        grant.decisions.of(Capability::SessionsDelete),
        Decision::Deny
    );
    assert_eq!(
        grant.decisions.of(Capability::SessionsPrompt),
        Decision::Ask
    );
    assert_eq!(
        grant.decisions.of(Capability::SessionsRead),
        Decision::Allow
    );
}

#[test]
fn a_devices_folders_count_only_inside_its_profiles_with_tilde_as_the_home() {
    let text = "[profiles.work]\nextends = \"chat\"\nfolders = [\"~/code\"]\n\n\
                [devices.phone]\nprofile = \"work\"\nfolders = [\"~/code/site\", \"/etc\"]\n";
    let grant = known(text, "phone");
    assert_eq!(grant.folders, Some(vec!["/home/me/code/site".to_owned()]));
    let start = Capability::SessionsStart;
    assert_eq!(
        grant.decide(start, &folder("/home/me/code/site/app")),
        Decision::Allow
    );
    assert_eq!(
        grant.decide(start, &folder("/home/me/code")),
        Decision::Deny
    );
    assert_eq!(
        grant.decide(start, &folder("/home/me/code/site-other")),
        Decision::Deny
    );
}

#[test]
fn harnesses_scope_the_scoped_capabilities_alone() {
    let grant = known(
        "[devices.phone]\nprofile = \"full\"\nharnesses = [\"alpha\"]\n",
        "phone",
    );
    assert_eq!(
        grant.decide(Capability::SessionsStart, &harness("beta")),
        Decision::Deny
    );
    assert_eq!(
        grant.decide(Capability::SessionsStart, &harness("alpha")),
        Decision::Allow
    );
    assert_eq!(
        grant.decide(Capability::SessionsCancel, &harness("beta")),
        Decision::Allow
    );
}

#[test]
fn an_unknown_expired_or_badly_profiled_device_gets_nothing() {
    let text = "[devices.old]\nprofile = \"chat\"\nexpires = \"2026-01-01\"\n\n\
                [devices.odd]\nprofile = \"nobody\"\n\n\
                [devices.ext]\nprofile = \"mine\"\n\n\
                [profiles.mine]\nextends = \"nobody\"\n";
    assert!(grant(text, "stranger").is_none());
    assert!(grant(text, "old").is_none());
    assert!(grant(text, "odd").is_none());
    assert!(grant(text, "ext").is_none());
}

#[test]
fn a_device_expires_after_its_day_not_on_it() {
    let text = "[devices.old]\nprofile = \"chat\"\nexpires = \"2026-11-22\"\n";
    assert!(grant(text, "old").is_some());
}

#[test]
fn a_grants_folders_are_read_by_their_real_path_once_with_the_file() {
    let root = std::env::temp_dir().join(format!("grants-{}", std::process::id()));
    std::fs::create_dir_all(root.join("code")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let linked = root.join("linked");
    drop(std::fs::remove_file(&linked));
    std::os::unix::fs::symlink("code", &linked).unwrap();
    let base = root.display().to_string();
    let real = |folder: &str| {
        let at = absolute_folder(folder, &base);
        std::fs::canonicalize(&at).map_or(at, |path| path.display().to_string())
    };
    let config = AccessConfig::parse(
        "[devices.phone]\nprofile = \"chat\"\nfolders = [\"~/linked\", \"~/gone\"]\n",
    )
    .unwrap();
    assert_eq!(config.folders(), vec!["~/linked", "~/gone"]);
    let grant = config
        .grant_for(&id("phone"), &day("2026-11-22"), &real)
        .unwrap();
    assert_eq!(
        grant.folders,
        Some(vec![format!("{base}/code"), format!("{base}/gone")])
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_owner_may_do_everything_and_local_is_the_owner_until_listed() {
    let owner = DeviceGrant::owner();
    assert!(
        Capability::ALL
            .iter()
            .all(|each| owner.decisions.of(*each) == Decision::Allow)
    );
    let today = day("2026-11-22");
    assert_eq!(
        AccessConfig::default().local_grant(&today, &home),
        Some(owner)
    );
    let listed = AccessConfig::parse("[devices.local]\nprofile = \"viewer\"\n").unwrap();
    let viewer = listed.local_grant(&today, &home).unwrap();
    assert_eq!(
        viewer.decisions.of(Capability::SessionsStart),
        Decision::Deny
    );
    assert!(
        BuiltIn::ALL
            .iter()
            .all(|each| BuiltIn::named(each.name()) == Some(*each))
    );
}

#[test]
fn the_ask_timeout_is_the_files_or_a_minute() {
    assert_eq!(AccessConfig::default().ask_timeout_seconds(), 60);
    let set = AccessConfig::parse("[defaults]\nask_timeout_seconds = 5\n").unwrap();
    assert_eq!(set.ask_timeout_seconds(), 5);
}

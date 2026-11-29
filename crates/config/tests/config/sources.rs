//! The three sources of harnesses (installed, detected, `harnesses.toml`) and their precedence.
//! The daemon has none of its own (D1).

use localixd_config::harnesses::UserConfig;
use localixd_config::merge::Sources;
use localixd_config::resolve::{Machine, resolve_harnesses};
use localixd_contracts::ext::harnesses::HarnessSource;
use localixd_harness::definition::HarnessDefinition;
use serde_json::json;

use super::support::{config, def, ids, json, merged, sourced};

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h16v16z"/></svg>"#;

fn first() -> HarnessDefinition {
    def(json!({ "id": "first", "name": "First", "argv": ["first"] }))
}

fn installed() -> HarnessDefinition {
    def(json!({ "id": "added", "name": "Added", "argv": ["/agents/added"] }))
}

/// A harness detection found: the command where it is, required, and the registry's icon.
fn found(id: &str, icon: &str) -> HarnessDefinition {
    def(json!({
        "id": id,
        "name": format!("Found {id}"),
        "icon": icon,
        "argv": [format!("/usr/local/bin/{id}"), "--acp"],
        "requires": [{ "command": format!("/usr/local/bin/{id}") }],
    }))
}

fn source_name(source: HarnessSource) -> &'static str {
    match source {
        HarnessSource::Installed => "installed",
        HarnessSource::Config => "config",
        HarnessSource::Detected => "detected",
    }
}

fn sources_of(toml: &str, detected: &[HarnessDefinition]) -> Vec<String> {
    sourced(&config(toml), &[first(), installed()], detected)
        .unwrap()
        .iter()
        .map(|each| format!("{}:{}", each.definition.id, source_name(each.source)))
        .collect()
}

#[test]
fn give_way_to_an_installed_harness_that_covers_their_registry_id() {
    let mut covering = first();
    covering.covers = Some(vec!["same-adapter".to_owned().try_into().unwrap()]);
    let mut twin = installed();
    twin.covers = Some(vec!["installed-twin".to_owned().try_into().unwrap()]);
    let detected = [
        found("same-adapter", ICON),
        found("installed-twin", ICON),
        found("other", ICON),
    ];
    let merged = merged(&UserConfig::default(), &[covering, twin], &detected).unwrap();
    assert_eq!(ids(&merged), ["first", "added", "other"]);
}

#[test]
fn come_last_and_are_marked_detected() {
    assert_eq!(
        sources_of("", &[found("elsewhere", ICON)]),
        ["first:installed", "added:installed", "elsewhere:detected"]
    );
}

#[test]
fn give_way_to_an_installed_harness_and_a_harnesses_toml_entry_of_one_id() {
    let toml = "[[harness]]\nid = \"mine\"\nname = \"Mine\"\nargv = [\"mine\"]\n";
    let detected = [
        found("first", ICON),
        found("added", ICON),
        found("mine", ICON),
    ];
    let merged = sourced(&config(toml), &[first(), installed()], &detected).unwrap();
    let firsts: Vec<(String, &str)> = merged
        .iter()
        .map(|each| {
            (
                each.definition.argv.args()[0].to_string(),
                source_name(each.source),
            )
        })
        .collect();
    assert_eq!(
        firsts,
        [
            ("first".to_owned(), "installed"),
            ("/agents/added".to_owned(), "installed"),
            ("mine".to_owned(), "config"),
        ]
    );
}

#[test]
fn disabled_true_hides_one() {
    let toml = "[[harness]]\nid = \"elsewhere\"\ndisabled = true\n";
    assert_eq!(
        sources_of(toml, &[found("elsewhere", ICON), found("other", ICON)]),
        ["first:installed", "added:installed", "other:detected"]
    );
}

#[test]
fn extends_changes_one_and_keeps_its_source() {
    let toml =
        "[[harness]]\nid = \"elsewhere\"\nextends = \"elsewhere\"\npassEnv = [\"EXAMPLE_KEY\"]\n";
    let merged = sourced(
        &config(toml),
        &[first(), installed()],
        &[found("elsewhere", ICON)],
    )
    .unwrap();
    assert_eq!(merged[2].source, HarnessSource::Detected);
    assert_eq!(
        json(&merged[2].definition)["passEnv"],
        json!(["EXAMPLE_KEY"])
    );
}

#[test]
fn a_change_to_a_harness_that_is_not_here_now_is_passed_over_a_typo_in_a_base_is_not() {
    let own = "[[harness]]\nid = \"gone\"\nextends = \"gone\"\npassEnv = [\"EXAMPLE_KEY\"]\n";
    assert_eq!(sources_of(own, &[]), ["first:installed", "added:installed"]);
    let typo = config("[[harness]]\nid = \"mine\"\nextends = \"gone\"\n");
    let error = sourced(&typo, &[first(), installed()], &[]).unwrap_err();
    assert_eq!(error.to_string(), "harness mine extends unknown gone");
}

#[test]
fn an_icon_that_is_not_a_plain_drawing_costs_the_icon_not_the_start() {
    let scripted = "<svg><script>alert(1)</script></svg>";
    let none = UserConfig::default();
    let kept = merged(&none, &[], &[found("elsewhere", scripted)]).unwrap();
    assert_eq!(kept[0].icon, None);
    assert_eq!(
        json(&kept[0])["argv"],
        json!(["/usr/local/bin/elsewhere", "--acp"])
    );
    let drawn = merged(&none, &[], &[found("elsewhere", ICON)]).unwrap();
    assert_eq!(drawn[0].icon.as_ref().unwrap().as_str(), ICON);
}

#[test]
fn each_harness_checked_against_the_machine_with_its_source() {
    let env = [
        ("PATH", "/usr/local/bin"),
        ("HOME", "/home/me"),
        ("EXAMPLE_KEY", "k"),
    ];
    let machine = Machine {
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        found: [(
            "/usr/local/bin/here".to_owned(),
            "/usr/local/bin/here".to_owned(),
        )]
        .into(),
        versions: std::collections::BTreeMap::new(),
    };
    let none = UserConfig::default();
    let detected = [found("here", ICON), found("gone", ICON)];
    let sources = Sources {
        config: &none,
        installed: &[first()],
        detected: &detected,
    };
    let harnesses = resolve_harnesses(sources, &machine).unwrap();
    let seen: Vec<(String, String, &str)> = harnesses
        .iter()
        .map(|each| {
            let state = serde_json::to_value(&each.state).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned();
            (
                each.info.id.to_string(),
                state,
                source_name(each.source.unwrap()),
            )
        })
        .collect();
    let want = [
        ("first", "ready", "installed"),
        ("here", "ready", "detected"),
        ("gone", "missing", "detected"),
    ];
    let want: Vec<(String, String, &str)> = want
        .iter()
        .map(|(a, b, c)| ((*a).to_owned(), (*b).to_owned(), *c))
        .collect();
    assert_eq!(seen, want);
    let env = &harnesses[1].env;
    assert_eq!(env.len(), 2);
    assert_eq!(
        (env["PATH"].as_str(), env["HOME"].as_str()),
        ("/usr/local/bin", "/home/me")
    );
}

fn added() -> HarnessDefinition {
    def(json!({
        "id": "example-agent",
        "name": "Example Agent",
        "argv": ["npx", "-y", "example-agent@1.2.3"],
        "requires": [{ "command": "npx" }],
    }))
}

fn adapter() -> HarnessDefinition {
    def(json!({ "id": "first", "name": "First", "argv": ["adapter"] }))
}

#[test]
fn lists_installed_then_the_persons_own() {
    let config = config("[[harness]]\nid = \"mine\"\nname = \"Mine\"\nargv = [\"mine\"]");
    let merged = merged(&config, &[adapter(), added()], &[]).unwrap();
    assert_eq!(ids(&merged), ["first", "example-agent", "mine"]);
}

#[test]
fn lets_harnesses_toml_extend_or_disable_an_installed_harness() {
    let extended = config(
        "[[harness]]\nid = \"example-agent\"\nextends = \"example-agent\"\npassEnv = [\"EXAMPLE_KEY\"]",
    );
    let merged_list = merged(&extended, &[adapter(), added()], &[]).unwrap();
    let mut want = json(&added());
    want["passEnv"] = json!(["EXAMPLE_KEY"]);
    want["env"] = json!({});
    assert_eq!(json(&merged_list[1]), want);
    let disabled = config("[[harness]]\nid = \"example-agent\"\ndisabled = true");
    assert_eq!(
        ids(&merged(&disabled, &[adapter(), added()], &[]).unwrap()),
        ["first"]
    );
}

#[test]
fn extends_any_harness_the_person_has_and_no_other() {
    let extended =
        config("[[harness]]\nid = \"mine\"\nextends = \"example-agent\"\nname = \"Mine\"");
    let merged_list = merged(&extended, &[added()], &[]).unwrap();
    assert_eq!(ids(&merged_list), ["example-agent", "mine"]);
    assert_eq!(json(&merged_list[1])["argv"], json(&added())["argv"]);
    let unknown = config("[[harness]]\nid = \"mine\"\nextends = \"first\"");
    let error = merged(&unknown, &[added()], &[]).unwrap_err();
    assert_eq!(error.to_string(), "harness mine extends unknown first");
}

#[test]
fn refuses_an_installed_harness_whose_icon_is_not_a_plain_drawing() {
    let mut scripted = added();
    scripted.icon = Some("<svg><script>alert(1)</script></svg>".try_into().unwrap());
    let error = merged(&UserConfig::default(), &[adapter(), scripted], &[]).unwrap_err();
    assert!(error.to_string().contains("icon"), "{error}");
}

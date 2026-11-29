//! Properties of `harnesses.toml` and the merge (V1, test-proptest-properties), seeded so a
//! failure repeats: every file the cases start from parses; an unknown key, at the top or in an
//! entry, is refused naming it; a definition reads back from what it writes; and the merge keeps
//! its laws against what each source promises.

use localixd_config::ConfigError;
use localixd_config::harnesses::UserConfig;
use localixd_contracts::ext::harnesses::HarnessSource;
use localixd_harness::definition::HarnessDefinition;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::json;

use super::support::{config, def, sourced};

pub(crate) fn seeded(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..Config::default()
    }
}

const TOP_KEYS: [&str; 2] = ["default", "harness"];
const ENTRY_KEYS: [&str; 11] = [
    "id",
    "name",
    "description",
    "icon",
    "argv",
    "env",
    "passEnv",
    "bind",
    "requires",
    "extends",
    "disabled",
];
/// Near misses of real keys, and keys a parser might treat specially.
const NEAR: [&str; 9] = [
    "ID",
    "Name",
    "pass_env",
    "passenv",
    "args",
    "shell",
    "cmd",
    "__proto__",
    "toString",
];
const VALUES: [&str; 8] = [
    "1",
    "true",
    "\"x\"",
    "[]",
    "[\"a\", \"b\"]",
    "{ a = 1 }",
    "1.5",
    "\"\"",
];

/// A key none of `known` is: a near miss, or up to 12 characters of letters, digits and more.
fn unknown_key(known: &'static [&'static str]) -> impl Strategy<Value = String> {
    let near = prop::sample::select(NEAR.to_vec()).prop_map(str::to_owned);
    let made = prop::collection::vec(
        prop::sample::select(
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-. éü模"
                .chars()
                .collect::<Vec<_>>(),
        ),
        1..=12,
    )
    .prop_map(|chars| chars.into_iter().collect::<String>());
    prop_oneof![3 => near, 7 => made]
        .prop_filter("an unknown key", move |key| !known.contains(&key.as_str()))
}

/// A valid entry of each kind, as TOML lines under `[[harness]]`.
fn entry(index: usize) -> impl Strategy<Value = Vec<String>> {
    let id = format!("h{index}");
    prop_oneof![
        Just(vec![
            format!("id = \"{id}\""),
            format!("name = \"H {index}\""),
            "argv = [\"agent\", \"--acp\"]".to_owned(),
            "passEnv = [\"H_*\"]".to_owned(),
        ]),
        Just(vec![
            format!("id = \"{id}\""),
            "extends = \"h0\"".to_owned(),
            "env = { H_A = \"1\" }".to_owned()
        ]),
        Just(vec![format!("id = \"{id}\""), "disabled = true".to_owned()]),
    ]
}

/// A file of one to three entries, perhaps with a default.
fn file() -> impl Strategy<Value = (Vec<String>, Vec<Vec<String>>)> {
    let entries = (1..=3_usize).prop_flat_map(|count| (0..count).map(entry).collect::<Vec<_>>());
    let top = prop::bool::ANY.prop_map(|default| {
        if default {
            vec!["default = \"h0\"".to_owned()]
        } else {
            vec![]
        }
    });
    (top, entries)
}

fn render(top: &[String], entries: &[Vec<String>]) -> String {
    let mut lines = top.to_vec();
    for entry in entries {
        lines.push("[[harness]]".to_owned());
        lines.extend(entry.iter().cloned());
    }
    lines.join("\n")
}

/// Refused by the file's rules, not by TOML: the text parsed and the key was what failed.
fn refused_key(text: &str, key: &str) -> Result<(), TestCaseError> {
    let error = UserConfig::parse(text).expect_err("an unknown key is refused");
    prop_assert!(
        toml::from_str::<toml::Table>(text).is_ok(),
        "the text is TOML: {text}"
    );
    let said = if let ConfigError::Entry { cause, .. } = &error {
        cause.to_string()
    } else {
        error.to_string()
    };
    prop_assert!(said.contains(key), "{said} does not name {key:?}");
    Ok(())
}

proptest! {
    #![proptest_config(seeded(300))]

    #[test]
    fn the_files_the_cases_start_from_parse((top, entries) in file()) {
        prop_assert_eq!(config(&render(&top, &entries)).entries().len(), entries.len());
    }

    #[test]
    fn an_unknown_key_at_the_top_level_is_refused(
        (top, entries) in file(),
        key in unknown_key(&TOP_KEYS),
        value in prop::sample::select(VALUES.to_vec()),
    ) {
        let mut top = top;
        top.push(format!("{} = {value}", serde_json::to_string(&key).unwrap()));
        refused_key(&render(&top, &entries), &key)?;
    }

    #[test]
    fn an_unknown_key_in_a_harness_entry_is_refused(
        (top, entries) in file(),
        target in any::<prop::sample::Index>(),
        at in any::<prop::sample::Index>(),
        key in unknown_key(&ENTRY_KEYS),
        value in prop::sample::select(VALUES.to_vec()),
    ) {
        let mut entries = entries;
        let entry = target.get_mut(&mut entries);
        let place = at.index(entry.len() + 1);
        entry.insert(place, format!("{} = {value}", serde_json::to_string(&key).unwrap()));
        refused_key(&render(&top, &entries), &key)?;
    }
}

/// Definitions of a few ids, some covering others, with or without an icon and an environment.
fn definition() -> impl Strategy<Value = HarnessDefinition> {
    let ids = prop::sample::select(vec!["a", "b", "c", "d", "e"]);
    (
        ids.clone(),
        prop::option::of(ids),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(id, covers, env, icon)| {
            let mut value =
                json!({ "id": id, "name": id.to_uppercase(), "argv": [format!("/bin/{id}")] });
            if let Some(covered) = covers {
                value["covers"] = json!([covered]);
            }
            if env {
                value["env"] = json!({ "A": id });
            }
            if icon {
                value["icon"] = json!("<svg><path/></svg>");
            }
            def(value)
        })
}

fn list() -> impl Strategy<Value = Vec<HarnessDefinition>> {
    prop::collection::vec(definition(), 0..5).prop_map(|mut list| {
        let mut seen = Vec::new();
        list.retain(|each| {
            let new = !seen.contains(&each.id);
            seen.push(each.id.clone());
            new
        });
        list
    })
}

proptest! {
    #![proptest_config(seeded(512))]

    #[test]
    fn a_definition_reads_back_from_what_it_writes_as_json_and_as_toml(definition in definition()) {
        let json = serde_json::to_value(&definition).unwrap();
        prop_assert_eq!(&serde_json::from_value::<HarnessDefinition>(json).unwrap(), &definition);
        let text = toml::to_string(&json!({ "harness": [&definition] })).unwrap();
        let read = config(&text);
        prop_assert!(matches!(&read.entries()[0], localixd_config::harnesses::Entry::Define(back) if **back == definition));
    }

    /// Each id once; an installed harness kept as it is, the first of an id; a found one after
    /// them and never over one, nor over one they cover.
    #[test]
    fn the_sources_give_way_in_order(installed in list(), detected in list()) {
        let merged = sourced(&UserConfig::default(), &installed, &detected).unwrap();
        let ids: Vec<_> = merged.iter().map(|each| each.definition.id.clone()).collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        prop_assert_eq!(unique.len(), ids.len(), "each id once");
        let mut want: Vec<(HarnessDefinition, HarnessSource)> = Vec::new();
        for each in &installed {
            if !want.iter().any(|(kept, _)| kept.id == each.id) {
                want.push((each.clone(), HarnessSource::Installed));
            }
        }
        let covered: Vec<_> = want.iter().flat_map(|(kept, _)| kept.covers.clone().unwrap_or_default()).collect();
        for each in &detected {
            if !want.iter().any(|(kept, _)| kept.id == each.id) && !covered.contains(&each.id) {
                want.push((each.clone(), HarnessSource::Detected));
            }
        }
        let got: Vec<_> = merged.into_iter().map(|each| (each.definition, each.source)).collect();
        prop_assert_eq!(got, want);
    }

    /// A hiding removes that id alone; a change to itself with nothing set keeps the harness,
    /// its environment made explicit; merging the merged list again changes nothing.
    #[test]
    fn hiding_changing_and_merging_again(installed in list(), detected in list(), pick in any::<prop::sample::Index>()) {
        let none = UserConfig::default();
        let merged = sourced(&none, &installed, &detected).unwrap();
        let definitions: Vec<_> = merged.iter().map(|each| each.definition.clone()).collect();
        let again = sourced(&none, &definitions, &[]).unwrap();
        prop_assert_eq!(again.iter().map(|each| &each.definition).collect::<Vec<_>>(), definitions.iter().collect::<Vec<_>>());
        if definitions.is_empty() {
            return Ok(());
        }
        let id = pick.get(&definitions).id.clone();
        let hidden = sourced(&config(&format!("[[harness]]\nid = \"{id}\"\ndisabled = true")), &installed, &detected).unwrap();
        let mut want = merged.clone();
        want.retain(|each| each.definition.id != id);
        prop_assert_eq!(hidden, want);
        let same = sourced(&config(&format!("[[harness]]\nid = \"{id}\"\nextends = \"{id}\"")), &installed, &detected).unwrap();
        let mut want = merged;
        for each in &mut want {
            if each.definition.id == id {
                each.definition.env = Some(each.definition.env.clone().unwrap_or_default());
            }
        }
        prop_assert_eq!(same, want);
    }
}

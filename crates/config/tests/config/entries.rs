//! A whole `[[harness]]` entry written into `harnesses.toml` and taken out again, as a client asks
//! (`_ai.localix/harnesses/add` with a command, `harnesses/remove`): the person's comments, other
//! entries and layout kept; an `extends` or `disabled` entry is never the daemon's to replace or
//! remove; and which harnesses `harnesses/remove` takes away.

use localixd_config::harnesses::{EntryEditError, EntryKind, UserConfig};
use localixd_contracts::ids::HarnessId;
use serde_json::json;

use super::support::{config, def, sourced};

const PERSON: &str = r#"# My harnesses, by hand.
default = "mine"

# The one I use most.
[[harness]]
id = "mine"   # keep this id
name = "Mine"
argv = ["mine", "--acp"]

# A change of an agent found here.
[[harness]]
id = "found-fast"
extends = "found"
argv = ["found", "--fast"]

[[harness]]
id = "hidden"
disabled = true
"#;

fn id(text: &str) -> HarnessId {
    HarnessId::try_from(text.to_owned()).unwrap()
}

fn other() -> localixd_harness::definition::HarnessDefinition {
    def(json!({
        "id": "other", "name": "Other agent", "argv": ["/opt/other/bin/other", "acp"],
        "env": { "OTHER_MODE": "acp" },
    }))
}

#[test]
fn a_whole_entry_is_added_after_the_last_with_every_comment_kept() {
    let text = UserConfig::with_defined(PERSON, &other(), false).unwrap();
    assert!(
        text.starts_with(PERSON),
        "the person's text is kept whole:\n{text}"
    );
    let read = config(&text);
    let ids: Vec<&str> = read.entries().iter().map(|e| e.id().as_str()).collect();
    assert_eq!(ids, ["mine", "found-fast", "hidden", "other"]);
    assert_eq!(read.default_harness().unwrap().as_str(), "mine");
    let added = read.entry(&id("other")).unwrap();
    assert_eq!(added.kind(), EntryKind::Define);
    assert!(text.contains("\n\n[[harness]]\nid = \"other\""), "{text}");
    assert!(text.contains("env = { OTHER_MODE = \"acp\" }"), "{text}");
}

#[test]
fn the_first_entry_of_an_absent_or_commented_file_keeps_its_comments_above() {
    let text = UserConfig::with_defined("", &other(), false).unwrap();
    assert_eq!(config(&text).entries().len(), 1, "{text}");
    let commented = "# Agents of my own go here.\n";
    let text = UserConfig::with_defined(commented, &other(), false).unwrap();
    assert!(text.starts_with(commented), "{text}");
    assert_eq!(config(&text).entries().len(), 1);
}

#[test]
fn an_inline_array_of_entries_takes_one_more() {
    let inline = "harness = [{ id = \"mine\", name = \"Mine\", argv = [\"mine\"] }]\n";
    let text = UserConfig::with_defined(inline, &other(), false).unwrap();
    let read = config(&text);
    assert_eq!(read.entries().len(), 2, "{text}");
    let removed = UserConfig::without_defined(&text, &id("mine")).unwrap();
    assert_eq!(config(&removed).entries().len(), 1, "{removed}");
}

#[test]
fn an_id_with_an_entry_is_refused_unless_a_whole_one_is_replaced() {
    let mine = def(json!({ "id": "mine", "name": "Mine 2", "argv": ["/bin/mine2"] }));
    let refused = UserConfig::with_defined(PERSON, &mine, false).unwrap_err();
    assert!(
        matches!(
            refused,
            EntryEditError::Taken {
                kind: EntryKind::Define,
                ..
            }
        ),
        "{refused}"
    );
    let text = UserConfig::with_defined(PERSON, &mine, true).unwrap();
    assert!(
        text.contains("id = \"mine\"   # keep this id"),
        "replaced in place:\n{text}"
    );
    assert!(
        text.contains("# The one I use most.\n[[harness]]"),
        "{text}"
    );
    let read = config(&text);
    assert_eq!(read.entries().first().unwrap().id().as_str(), "mine");
    let defined = def(json!({ "id": "mine", "name": "Mine 2", "argv": ["/bin/mine2"] }));
    assert_eq!(
        read.entries().first().unwrap(),
        &localixd_config::harnesses::Entry::Define(Box::new(defined))
    );
    for (taken, kind) in [
        ("found-fast", EntryKind::Change),
        ("hidden", EntryKind::Disabled),
    ] {
        let same = def(json!({ "id": taken, "name": "X", "argv": ["x"] }));
        for replace in [false, true] {
            let refused = UserConfig::with_defined(PERSON, &same, replace).unwrap_err();
            assert!(
                matches!(&refused, EntryEditError::Taken { kind: k, .. } if *k == kind),
                "{taken}: {refused}"
            );
        }
    }
}

#[test]
fn a_whole_entry_is_removed_with_its_own_comments_only() {
    let text = UserConfig::without_defined(PERSON, &id("mine")).unwrap();
    assert!(
        !text.contains("The one I use most"),
        "its own comment goes:\n{text}"
    );
    assert!(
        text.starts_with("# My harnesses, by hand.\ndefault = \"mine\"\n"),
        "{text}"
    );
    assert!(
        text.contains("# A change of an agent found here."),
        "{text}"
    );
    let ids: Vec<String> = config(&text)
        .entries()
        .iter()
        .map(|e| e.id().to_string())
        .collect();
    assert_eq!(ids, ["found-fast", "hidden"]);
}

#[test]
fn an_extends_or_disabled_entry_or_an_unknown_id_is_not_removed() {
    for (taken, kind) in [
        ("found-fast", EntryKind::Change),
        ("hidden", EntryKind::Disabled),
    ] {
        let refused = UserConfig::without_defined(PERSON, &id(taken)).unwrap_err();
        assert!(
            matches!(&refused, EntryEditError::NotWhole { kind: k, .. } if *k == kind),
            "{taken}: {refused}"
        );
        assert!(refused.to_string().contains(taken), "{refused}");
    }
    let refused = UserConfig::without_defined(PERSON, &id("nobody")).unwrap_err();
    assert!(matches!(refused, EntryEditError::Absent(_)), "{refused}");
}

#[test]
fn text_that_is_not_a_valid_file_is_refused_and_nothing_written() {
    let refused = UserConfig::with_defined("[[harness]]\nid = 1\n", &other(), false).unwrap_err();
    assert!(matches!(refused, EntryEditError::Config(_)), "{refused}");
}

#[test]
fn what_harnesses_remove_takes_away_is_marked_removable() {
    let person = config(PERSON);
    let installed = [
        def(json!({ "id": "added", "name": "Added", "argv": ["/a"] })),
        def(json!({ "id": "added-too", "name": "Added too", "argv": ["/b"] })),
    ];
    let detected = [
        def(json!({ "id": "found", "name": "Found", "argv": ["found"] })),
        def(json!({ "id": "hidden", "name": "Hidden", "argv": ["hidden"] })),
    ];
    let changes = config(
        "[[harness]]\nid = \"added\"\nextends = \"added\"\nargv = [\"/a\", \"-v\"]\n\n\
         [[harness]]\nid = \"added-fast\"\nextends = \"added-too\"\n",
    );
    let removable = |config: &UserConfig| -> Vec<(String, bool)> {
        sourced(config, &installed, &detected)
            .unwrap()
            .into_iter()
            .map(|each| (each.definition.id.to_string(), each.removable))
            .collect()
    };
    assert_eq!(
        removable(&person),
        [
            ("added".to_owned(), true),
            ("added-too".to_owned(), true),
            ("found".to_owned(), false),
            ("mine".to_owned(), true),
            ("found-fast".to_owned(), false),
        ]
    );
    assert_eq!(
        removable(&changes),
        [
            ("added".to_owned(), true),
            ("added-too".to_owned(), true),
            ("found".to_owned(), false),
            ("hidden".to_owned(), false),
            ("added-fast".to_owned(), false),
        ]
    );
}

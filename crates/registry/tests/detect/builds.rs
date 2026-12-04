//! Registry builds on PATH, found by name and folder; and a path that never answers.

use super::entries::{entry, entry_with, npx_json};
use super::tree::{Node, Tree, link, manifest, text};
use super::{PKG, argv, found, machine, run};
use localixd_registry::{Entry, How, detect_with};
use serde_json::json;

/// An entry whose darwin-aarch64 build runs `cmd acp`.
fn build(cmd: &str, id: &str) -> Entry {
    let mut json = npx_json();
    json["id"] = json!(id);
    json["distribution"] = json!({
        "binary": { "darwin-aarch64": { "archive": "https://e.example/a.tgz", "cmd": cmd, "args": ["acp"] } },
    });
    entry(&json)
}

/// A Homebrew formula's command, linked from its bin folder into its own cellar folder.
fn cellar(formula: &str) -> Vec<(String, Node)> {
    vec![
        (
            "/opt/homebrew/bin/agent".to_owned(),
            link(format!("../Cellar/{formula}/1.0/bin/agent")),
        ),
        (
            format!("/opt/homebrew/Cellar/{formula}/1.0/bin/agent"),
            text("build"),
        ),
    ]
}

#[test]
fn a_compound_name_is_enough_if_it_is_an_executable_file_outside_the_daemon_home() {
    let spec = vec![
        (
            "/home/me/.lr/agents/example-agent/1.2.3/dist/example-agent".to_owned(),
            text("build"),
        ),
        (
            "/home/me/.lr/bin/example-agent".to_owned(),
            link("../agents/example-agent/1.2.3/dist/example-agent"),
        ),
        (
            "/usr/local/bin/example-agent".to_owned(),
            Node::File {
                text: "not runnable".to_owned(),
                executable: false,
            },
        ),
        ("/opt/bin/example-agent".to_owned(), text("build")),
    ];
    assert_eq!(
        found(
            &[build("./dist/example-agent", "example-agent")],
            spec,
            "/home/me/.lr/bin:/usr/local/bin:/opt/bin"
        ),
        vec![(argv(&["/opt/bin/example-agent", "acp"]), How::Binary)]
    );
}

#[test]
fn no_build_for_this_platform_or_a_name_under_four_characters_is_nothing() {
    let spec = vec![
        ("/opt/bin/abc".to_owned(), text("build")),
        ("/opt/bin/example-agent".to_owned(), text("build")),
    ];
    let linux = entry_with(
        &json!({ "linux-x86_64": { "archive": "https://e.example/a.tgz", "cmd": "./example-agent" } }),
        None,
        None,
    );
    assert_eq!(
        found(&[build("./abc", "example-agent"), linux], spec, "/opt/bin"),
        vec![]
    );
}

#[test]
fn a_plain_word_needs_its_makers_folder_a_folder_of_the_bare_word_is_not_one() {
    let word = build("./bin/agent", "example-agent");
    let plain = vec![("/usr/local/bin/agent".to_owned(), text("build"))];
    assert_eq!(
        found(std::slice::from_ref(&word), plain, "/usr/local/bin"),
        vec![]
    );
    assert_eq!(
        found(
            std::slice::from_ref(&word),
            cellar("agent"),
            "/opt/homebrew/bin"
        ),
        vec![]
    );
    assert_eq!(
        found(
            std::slice::from_ref(&word),
            cellar("acme-agent-cli"),
            "/opt/homebrew/bin"
        )
        .len(),
        1
    );
    let own = vec![("/home/me/.agent/bin/agent".to_owned(), text("build"))];
    assert_eq!(
        found(&[word], own, "/home/me/.agent/bin"),
        vec![(argv(&["/home/me/.agent/bin/agent", "acp"]), How::Binary)]
    );
}

#[test]
fn an_entry_of_the_daemons_own_list_is_found_by_its_name_alone() {
    let own = localixd_registry::extra::built_in();
    let id = own[0].id.clone();
    let spec = || vec![("/home/me/.local/bin/llx".to_owned(), text("build"))];
    assert_eq!(
        found(&own, spec(), "/home/me/.local/bin"),
        vec![(argv(&["/home/me/.local/bin/llx", "acp"]), How::Binary)],
        "{id}: a short, plain name in a shared folder"
    );
    let stranger = build("./llx", "someone-elses");
    assert_eq!(found(&[stranger], spec(), "/home/me/.local/bin"), vec![]);
}

#[test]
fn two_entries_that_would_run_the_same_argv_are_one_the_first_id_kept() {
    let mut tree = Tree::new(
        vec![("/opt/bin/example-agent".to_owned(), text("build"))],
        &[],
    );
    let entries = [
        build("./example-agent", "zeta"),
        build("./x/example-agent", "alpha"),
    ];
    let ids: Vec<String> = run(&entries, &mut tree, "/opt/bin")
        .into_iter()
        .map(|harness| harness.definition.id.to_string())
        .collect();
    assert_eq!(ids, vec!["alpha"]);
}

#[test]
fn an_entry_whose_id_is_not_a_harness_id_is_left_out() {
    let spec = vec![("/opt/bin/example-agent".to_owned(), text("build"))];
    assert_eq!(
        found(&[build("./example-agent", "Bad_Id")], spec, "/opt/bin"),
        vec![]
    );
}

#[test]
fn a_path_that_never_answers_costs_only_what_waits_on_it() {
    let stuck = "/home/me/Documents";
    let spec = vec![
        (format!("{stuck}/bin/example-agent"), text("build")),
        (
            "/opt/bin/example".to_owned(),
            link(format!("{stuck}/lib{PKG}/run.js")),
        ),
        (
            format!("{stuck}/lib{PKG}/run.js"),
            text("#!/usr/bin/env node"),
        ),
        (
            format!("{stuck}/lib{PKG}/package.json"),
            text(manifest("@example/agent", &json!("run.js"))),
        ),
        ("/opt/bin/example-agent".to_owned(), text("build")),
    ];
    let mut tree = Tree::new(spec, &[stuck]);
    let entries = [entry(&npx_json()), build("./example-agent", "build-agent")];
    let found = detect_with(
        &entries,
        &machine(&format!("{stuck}/bin:/opt/bin"), &[]),
        |read| tree.answer(read),
    );
    let launches: Vec<&str> = found
        .iter()
        .map(|harness| harness.definition.argv.args()[0].as_str())
        .collect();
    assert_eq!(launches, vec!["/opt/bin/example-agent"]);
    assert!(tree.asked.contains(&format!("list {stuck}/bin")));
    assert!(
        tree.asked
            .contains(&format!("head {stuck}/lib{PKG}/package.json"))
    );
}

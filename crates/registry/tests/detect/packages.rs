//! npm and Python packages on PATH, found by where their commands lead.

use super::entries::{entry, entry_with, npx_json};
use super::tree::{Node, Tree, link, manifest, text};
use super::{PKG, argv, found, run};
use localixd_registry::How;
use serde_json::json;

const NVM: &str = "/home/me/.nvm/versions/node/v25/bin";

fn nvm_tree() -> Vec<(String, Node)> {
    vec![
        (
            format!("{NVM}/example"),
            link(format!("../lib{PKG}/bundle/agent.js")),
        ),
        (
            format!("/home/me/.nvm/versions/node/v25/lib{PKG}/bundle/agent.js"),
            text("#!/usr/bin/env node"),
        ),
        (
            format!("/home/me/.nvm/versions/node/v25/lib{PKG}/package.json"),
            text(manifest(
                "@example/agent",
                &json!({ "example": "bundle/agent.js" }),
            )),
        ),
    ]
}

fn bun_tree() -> Vec<(String, Node)> {
    vec![
        (
            "/home/me/.bun/bin/example".to_owned(),
            link(format!("../install/global{PKG}/dist/cli.js")),
        ),
        (
            format!("/home/me/.bun/install/global{PKG}/dist/cli.js"),
            text("#!/usr/bin/env node"),
        ),
        (
            format!("/home/me/.bun/install/global{PKG}/package.json"),
            text(manifest("@example/agent", &json!("dist/cli.js"))),
        ),
    ]
}

#[test]
fn npm_global_under_nvm_the_link_into_node_modules_is_the_package_run_with_its_args() {
    let mut tree = Tree::new(nvm_tree(), &[]);
    let found = run(&[entry(&npx_json())], &mut tree, &format!("{NVM}:/usr/bin"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].how, How::Npx);
    let definition = serde_json::to_value(&found[0].definition).unwrap();
    assert_eq!(
        definition,
        json!({
            "id": "example-agent",
            "name": "Example Agent",
            "description": "An agent for the tests",
            "argv": [format!("{NVM}/example"), "--acp"],
            "requires": [{ "command": format!("{NVM}/example") }],
        })
    );
}

#[test]
fn buns_global_folder_its_bin_given_as_one_string() {
    assert_eq!(
        found(&[entry(&npx_json())], bun_tree(), "/home/me/.bun/bin"),
        vec![(argv(&["/home/me/.bun/bin/example", "--acp"]), How::Npx)]
    );
}

#[test]
fn pnpms_shell_shim_the_package_file_it_names_found_under_basedir() {
    let pnpm = "/home/me/pnpm/global/5/.pnpm";
    let store = format!("{pnpm}/@example+agent@1.2.3{PKG}");
    let shim = format!(
        "#!/bin/sh\nexport NODE_PATH=\"{store}/bin/node_modules:{store}/node_modules:{pnpm}/node_modules\"\n\
         exec node \"$basedir/global/5/.pnpm/@example+agent@1.2.3{PKG}/bin/run.js\" \"$@\""
    );
    let spec = vec![
        ("/home/me/pnpm/example".to_owned(), text(shim)),
        (format!("{store}/bin/run.js"), text("#!/usr/bin/env node")),
        (
            format!("{store}/package.json"),
            text(manifest(
                "@example/agent",
                &json!({ "example": "bin/run.js" }),
            )),
        ),
    ];
    assert_eq!(
        found(&[entry(&npx_json())], spec, "/home/me/pnpm"),
        vec![(argv(&["/home/me/pnpm/example", "--acp"]), How::Npx)]
    );
}

#[test]
fn a_program_of_the_same_name_that_is_not_the_package_is_not_taken() {
    let spec = vec![
        (
            "/usr/local/bin/example".to_owned(),
            text("\u{7f}ELF a compiled program"),
        ),
        (
            "/opt/bin/example".to_owned(),
            link("../lib/node_modules/other-tool/bin/example"),
        ),
        (
            "/opt/lib/node_modules/other-tool/bin/example".to_owned(),
            text("#!/usr/bin/env node"),
        ),
        (
            "/opt/lib/node_modules/other-tool/package.json".to_owned(),
            text(manifest("other-tool", &json!("bin/example"))),
        ),
    ];
    assert_eq!(
        found(&[entry(&npx_json())], spec, "/usr/local/bin:/opt/bin"),
        vec![]
    );
}

#[test]
fn a_folder_named_like_the_package_whose_manifest_names_another_is_not_it() {
    let spec = vec![
        (
            "/opt/bin/example".to_owned(),
            link(format!("../lib{PKG}/run.js")),
        ),
        (format!("/opt/lib{PKG}/run.js"), text("#!/usr/bin/env node")),
        (
            format!("/opt/lib{PKG}/package.json"),
            text(manifest("@someone/else", &json!("run.js"))),
        ),
    ];
    assert_eq!(found(&[entry(&npx_json())], spec, "/opt/bin"), vec![]);
}

#[test]
fn only_the_bin_npx_runs_the_one_named_after_the_package_when_it_has_several() {
    let spec = vec![
        (
            "/opt/bin/agent-helper".to_owned(),
            link(format!("../lib{PKG}/helper.js")),
        ),
        (
            "/opt/bin/agent".to_owned(),
            link(format!("../lib{PKG}/main.js")),
        ),
        (
            format!("/opt/lib{PKG}/helper.js"),
            text("#!/usr/bin/env node"),
        ),
        (
            format!("/opt/lib{PKG}/main.js"),
            text("#!/usr/bin/env node"),
        ),
        (
            format!("/opt/lib{PKG}/package.json"),
            text(manifest(
                "@example/agent",
                &json!({ "agent-helper": "helper.js", "agent": "main.js" }),
            )),
        ),
    ];
    assert_eq!(
        found(&[entry(&npx_json())], spec, "/opt/bin"),
        vec![(argv(&["/opt/bin/agent", "--acp"]), How::Npx)]
    );
}

#[test]
fn the_first_install_on_path_wins_a_relative_path_folder_is_never_read() {
    let mut spec = nvm_tree();
    spec.extend(bun_tree());
    let mut tree = Tree::new(spec, &[]);
    let found = run(
        &[entry(&npx_json())],
        &mut tree,
        &format!("bin:/home/me/.bun/bin:{NVM}"),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].definition.argv.args()[0].as_str(),
        "/home/me/.bun/bin/example"
    );
    assert!(!tree.asked.contains(&"list bin".to_owned()));
}

const TOOL: &str = "/home/me/.local/share/uv/tools/example-agent/bin/example-agent";

#[test]
fn uvs_tool_link_named_like_the_package_is_taken() {
    let uvx = entry_with(&json!({}), None, Some("example-agent==1.2.3"));
    let spec = vec![
        ("/home/me/.local/bin/example-agent".to_owned(), link(TOOL)),
        (TOOL.to_owned(), text("#!/python")),
    ];
    assert_eq!(
        found(&[uvx], spec, "/home/me/.local/bin"),
        vec![(
            argv(&["/home/me/.local/bin/example-agent", "serve"]),
            How::Uvx
        )]
    );
}

#[test]
fn a_plain_file_of_that_name_or_a_link_into_another_tool_is_not() {
    let uvx = entry_with(&json!({}), None, Some("example-agent==1.2.3"));
    let other = "/home/me/.local/share/uv/tools/another/bin/example-agent";
    let spec = vec![
        ("/usr/local/bin/example-agent".to_owned(), text("#!/bin/sh")),
        ("/home/me/.local/bin/example-agent".to_owned(), link(other)),
        (other.to_owned(), text("#!/python")),
    ];
    assert_eq!(
        found(&[uvx], spec, "/usr/local/bin:/home/me/.local/bin"),
        vec![]
    );
}

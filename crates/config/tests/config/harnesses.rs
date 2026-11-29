//! The person's `harnesses.toml`: what it may say, what it refuses, and how it reads.

use localixd_config::ConfigError;
use localixd_config::harnesses::UserConfig;
use serde_json::json;

use super::support::{config, def, ids, json, merged};

/// Two harnesses the person added from the registry (`harnesses.installed.json`).
fn added() -> Vec<localixd_harness::definition::HarnessDefinition> {
    vec![
        def(
            json!({ "id": "agent-one", "name": "Agent One", "argv": ["/agents/one"], "env": { "A": "1" } }),
        ),
        def(json!({ "id": "agent-two", "name": "Agent Two", "argv": ["/agents/two"] })),
    ]
}

fn entry(command: &str) -> String {
    format!("[[harness]]\nid = \"x\"\nname = \"X\"\nargv = [{command:?}, \"./arg\"]")
}

fn refusal(text: &str) -> String {
    UserConfig::parse(text).unwrap_err().to_string()
}

#[test]
fn adds_an_acp_agent_of_their_own_with_one_entry() {
    let config = config(
        r#"
      default = "my-agent"
      [[harness]]
      id = "my-agent"
      name = "My agent"
      argv = ["my-agent", "--acp"]
      passEnv = ["MY_AGENT_*"]
    "#,
    );
    assert_eq!(config.default_harness().unwrap().as_str(), "my-agent");
    let merged = merged(&config, &added(), &[]).unwrap();
    assert_eq!(ids(&merged), ["agent-one", "agent-two", "my-agent"]);
}

#[test]
fn changes_an_added_harness_by_extending_it_and_hides_one_by_disabling_it() {
    let config = config(
        r#"
      [[harness]]
      id = "agent-one"
      extends = "agent-one"
      env = { B = "2" }
      [[harness]]
      id = "agent-two"
      disabled = true
    "#,
    );
    let merged = merged(&config, &added(), &[]).unwrap();
    assert_eq!(merged.len(), 1);
    assert_eq!(
        json(&merged[0]),
        json!({ "id": "agent-one", "name": "Agent One", "argv": ["/agents/one"], "env": { "A": "1", "B": "2" } })
    );
}

#[test]
fn refuses_an_unknown_key_a_bad_id_and_an_empty_argv() {
    for text in [
        "[[harness]]\nid = \"x\"\nname = \"X\"\nargv = [\"x\"]\nshell = true",
        "[[harness]]\nid = \"Bad Id\"\nname = \"X\"\nargv = [\"x\"]",
        "[[harness]]\nid = \"x\"\nname = \"X\"\nargv = []",
        "unknown = 1",
    ] {
        assert!(UserConfig::parse(text).is_err(), "{text}");
    }
}

#[test]
fn refuses_to_extend_what_does_not_exist() {
    let config = config("[[harness]]\nid = \"x\"\nextends = \"nowhere\"");
    let error = merged(&config, &added(), &[]).unwrap_err();
    assert!(
        error.to_string().contains("extends unknown nowhere"),
        "{error}"
    );
}

#[test]
fn refuses_an_environment_variable_name_that_is_not_one() {
    for name in ["lower", "1ST", "A-B", "A B", ""] {
        let text = format!(
            "[[harness]]\nid = \"x\"\nname = \"X\"\nargv = [\"x\"]\nenv = {{ \"{name}\" = \"v\" }}"
        );
        assert!(
            refusal(&text).contains("an environment variable name"),
            "{name}"
        );
    }
    let extended = "[[harness]]\nid = \"x\"\nextends = \"x\"\nenv = { \"bad\" = \"v\" }";
    assert!(refusal(extended).contains("an environment variable name"));
    config("[[harness]]\nid = \"x\"\nname = \"X\"\nargv = [\"x\"]\nenv = { _A1 = \"v\" }");
}

#[test]
fn runs_an_absolute_path_or_a_bare_command_never_a_relative_path() {
    for command in ["/usr/local/bin/agent", "agent", "my-agent.sh"] {
        assert_eq!(config(&entry(command)).entries().len(), 1, "{command}");
    }
    for command in ["./agent", "bin/agent", "../agent", "a/"] {
        assert!(
            refusal(&entry(command)).contains("argv[0] must be an absolute path"),
            "{command}"
        );
    }
    let extended = "[[harness]]\nid = \"x\"\nextends = \"x\"\nargv = [\"./x\"]";
    assert!(refusal(extended).contains("argv[0] must be an absolute path"));
}

#[test]
fn refuses_the_same_id_twice_naming_it() {
    let text = r#"
      [[harness]]
      id = "mine"
      name = "Mine"
      argv = ["mine"]
      [[harness]]
      id = "mine"
      disabled = true
    "#;
    let error = UserConfig::parse(text).unwrap_err();
    assert!(matches!(error, ConfigError::Twice(_)));
    assert_eq!(
        error.to_string(),
        "harness mine is listed twice in harnesses.toml"
    );
}

#[test]
fn an_entry_is_one_of_three_never_two() {
    for text in [
        "[[harness]]\nid = \"x\"\ndisabled = false",
        "[[harness]]\nid = \"x\"\ndisabled = true\nextends = \"x\"",
        "[[harness]]\nid = \"x\"\ndisabled = true\nname = \"X\"",
        "[[harness]]\nid = \"x\"\nname = \"X\"",
    ] {
        assert!(UserConfig::parse(text).is_err(), "{text}");
    }
}

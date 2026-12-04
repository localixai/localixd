//! `limits` as a definition writes them: one of `window` and `each`, a word in `_meta` or, with
//! `ask`, in the program's answer, and an ask whose last message is a request. What reads is
//! written back as it was.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a broken fixture is the test's failure"
)]

use localixd_harness::rules::{LimitRules, Names, Source};
use serde_json::{Value, json};

fn read(value: Value) -> Result<LimitRules, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

fn stream(more: &Value) -> Value {
    let mut rules = json!({
        "at": ["_meta", "vendor.example/limit"], "used": ["used"], "usedOf": 1,
        "windows": { "short": { "id": "five_hour", "label": "5-hour" } },
    });
    for (key, value) in more.as_object().unwrap() {
        rules[key] = value.clone();
    }
    rules
}

fn ask() -> Value {
    json!({
        "command": ["agent", "serve"],
        "calls": [
            { "method": "initialize", "params": { "clientInfo": { "name": "localixd" } } },
            { "method": "initialized", "notification": true },
            { "method": "limits/read" },
        ],
    })
}

#[test]
fn a_word_names_its_windows_by_exactly_one_of_window_and_each() {
    let one = read(stream(&json!({ "window": ["kind"] }))).unwrap();
    assert!(matches!(one.names, Names::One(_)));
    let each = read(stream(&json!({ "each": ["windows"] }))).unwrap();
    assert!(matches!(each.names, Names::Each(_)));
    for both_or_neither in [
        json!({ "window": ["kind"], "each": ["windows"] }),
        json!({}),
    ] {
        let error = read(stream(&both_or_neither)).unwrap_err();
        assert!(error.contains("exactly one of window and each"), "{error}");
    }
}

#[test]
fn a_streamed_word_is_in_meta_and_an_asked_one_in_the_answer() {
    let error = read(stream(&json!({ "each": ["w"], "at": ["update", "x"] }))).unwrap_err();
    assert!(error.contains("a path that begins with _meta"), "{error}");
    let asked = read(stream(
        &json!({ "each": ["w"], "at": ["result"], "ask": ask() }),
    ))
    .unwrap();
    let Source::Ask(asked, at) = &asked.source else {
        panic!("an asked word: {asked:?}");
    };
    assert_eq!(at.inside().len(), 0);
    assert_eq!(asked.command().args().len(), 2);
    assert_eq!(asked.calls().len(), 3);
    let in_meta = read(stream(&json!({ "each": ["w"], "ask": ask() }))).unwrap_err();
    assert!(
        in_meta.contains("a path that begins with result"),
        "{in_meta}"
    );
}

#[test]
fn an_ask_ends_with_a_request_and_runs_a_literal_command() {
    let mut ending = ask();
    ending["calls"][2]["notification"] = json!(true);
    let rules = json!({ "each": ["w"], "at": ["result"], "ask": ending });
    let error = read(stream(&rules)).unwrap_err();
    assert!(error.contains("last one is a request"), "{error}");
    let mut relative = ask();
    relative["command"] = json!(["bin/agent"]);
    let rules = json!({ "each": ["w"], "at": ["result"], "ask": relative });
    assert!(read(stream(&rules)).is_err());
    let mut unknown = ask();
    unknown["shell"] = json!(true);
    let rules = json!({ "each": ["w"], "at": ["result"], "ask": unknown });
    assert!(read(stream(&rules)).is_err());
}

#[test]
fn rules_are_written_back_as_they_were_read() {
    for rules in [
        stream(&json!({ "window": ["kind"], "resets": ["r"], "resetsIn": "seconds" })),
        stream(&json!({ "each": ["w"], "at": ["result", "limits"], "ask": ask() })),
    ] {
        let read = read(rules.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), rules);
    }
}

#[test]
fn rules_read_from_toml_as_a_person_writes_them() {
    let text = r#"
at = ["result"]
each = ["rateLimits"]
used = ["usedPercent"]
usedOf = 100
resets = ["resetsAt"]
windows = { primary = { id = "five_hour", label = "5-hour" } }

[ask]
command = ["agent", "app-server"]
calls = [
  { method = "initialize", params = { clientInfo = { name = "localixd", version = "1" } } },
  { method = "initialized", notification = true },
  { method = "limits/read" },
]
"#;
    let rules: LimitRules = toml::from_str(text).unwrap();
    let Source::Ask(asked, _) = rules.source else {
        panic!("an asked word");
    };
    let params = asked.calls()[0].params.as_ref().unwrap();
    assert_eq!(params["clientInfo"]["name"], json!("localixd"));
}

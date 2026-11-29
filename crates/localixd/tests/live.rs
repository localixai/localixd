//! The live check (`localixd-conformance`'s `live`, docs/development.md "The live check") proved on
//! the test kit's fake agent: the whole scenario, every message both ways held to the official v2
//! schema and to `ai.localix.schema.json`, and nothing found. The prompts are the fake's scripts
//! (`say OK`, then `permit`, which asks a permission and says which option it was given), so the
//! run goes through a reply, a question answered by its allow-once option and a tool call; the fake
//! makes no file. `--acp 1` runs the same as a v1 client through the daemon's translator, held to
//! v1's schema.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code: a broken fixture is the test's failure (clippy.toml allows this in #[test] fns only)"
)]

use localixd_conformance::live::{self, Config, FileOutcome, HarnessSpec};
use localixd_conformance::{Home, Version};
use std::path::PathBuf;

fn fake_config(home: &Home, model: &str) -> Config {
    let spec = HarnessSpec::parse(&format!("fake={model}")).unwrap();
    let mut config = Config::new(
        PathBuf::from(env!("CARGO_BIN_EXE_localixd")),
        home.path().to_owned(),
        home.work().to_owned(),
        vec![spec],
    );
    config.prompts = ["say OK".to_owned(), "permit".to_owned()];
    config.env = vec![
        ("LOCALIXD_LOG".to_owned(), "warn".to_owned()),
        // No registry is read: a run sees only the fake.
        (
            "LOCALIXD_REGISTRY_URL".to_owned(),
            "file:///nonexistent/registry.json".to_owned(),
        ),
    ];
    config
}

#[test]
fn the_whole_scenario_on_the_fake_finds_nothing() {
    let home = Home::new();
    let report = live::run(&fake_config(&home, "fake/smart"));
    let findings: Vec<_> = report.findings().collect();
    assert!(findings.is_empty(), "{findings:#?}");
    let [run] = &report.runs[..] else {
        panic!("one run")
    };
    assert_eq!(run.harness_name.as_deref(), Some("Fake"));
    assert_eq!(
        run.harness_version.as_deref(),
        Some("1.0.0"),
        "the version the fake says of itself at initialize, as the daemon tells it"
    );
    let table = report.markdown();
    assert!(table.contains("Fake, 1.0.0"), "{table}");
    assert!(
        run.daemon
            .as_deref()
            .is_some_and(|daemon| daemon.starts_with("localixd"))
    );
    assert_eq!(run.model_set.as_deref(), Some("fake/smart"));
    assert_eq!(run.thought_level, None, "the fake has no thought level");
    let [reply, file] = &run.turns[..] else {
        panic!("two turns")
    };
    assert_eq!(reply.text, "OK");
    assert_eq!(
        file.text, "chose allow",
        "the permission was answered by its allow_once option"
    );
    for turn in [reply, file] {
        assert_eq!(turn.stop_reason.as_deref(), Some("end_turn"));
        assert!(turn.first_chunk_ms.is_some() && turn.end_ms >= turn.first_chunk_ms);
    }
    assert_eq!((run.tool_calls, run.asks), (1, 1));
    assert!(
        run.updates
            .get("agent_message_chunk")
            .is_some_and(|count| *count >= 2)
    );
    assert_eq!(run.file, FileOutcome::Missing);
    assert_eq!(run.listed, Some(true));
    assert!(run.resumed);
    let timings = &run.timings;
    for took in [
        timings.initialize_ms,
        timings.new_session_ms,
        timings.set_model_ms,
        timings.list_ms,
        timings.resume_ms,
    ] {
        assert!(took.is_some_and(|ms| ms > 0.0), "{timings:?}");
    }
    for rss in [
        run.memory.idle,
        run.memory.after_session,
        run.memory.after_turns,
    ] {
        assert!(
            rss.is_some_and(|rss| rss.daemon_mib > 0.0),
            "{:?}",
            run.memory
        );
    }
    assert!(
        run.memory
            .after_turns
            .is_some_and(|rss| rss.harness_processes >= 1)
    );

    let out = tempfile::tempdir().unwrap();
    let (json, markdown) = report.write(out.path()).unwrap();
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    assert_eq!(written["runs"][0]["modelSet"], "fake/smart");
    let table = std::fs::read_to_string(markdown).unwrap();
    assert!(
        table.contains("| Measure | fake |") && table.contains("## Findings (0)"),
        "{table}"
    );
}

/// A model the session does not offer is a finding naming what it offers, and the run goes on.
#[test]
fn a_model_not_offered_is_a_finding() {
    let home = Home::new();
    let report = live::run(&fake_config(&home, "fake/none"));
    let details: Vec<&str> = report
        .findings()
        .map(|finding| finding.detail.as_str())
        .collect();
    assert_eq!(details.len(), 1, "{details:?}");
    assert!(details[0].contains("fake/none is not offered") && details[0].contains("fake/fast"));
    assert!(report.runs[0].resumed);
}

/// `--acp 1`: the whole scenario as a v1 client (every message held to v1's schema, a prompt's
/// end its `{stopReason}` answer) on the fake, through the translator, finds nothing; and so does
/// the list-only run.
#[test]
fn the_whole_scenario_in_v1_finds_nothing() {
    let home = Home::new();
    let mut config = fake_config(&home, "fake/smart");
    config.acp = Version::V1;
    // The fake answers at once: a step that waits is a failure within seconds, not minutes.
    config.answer_within = std::time::Duration::from_secs(20);
    config.turn_within = std::time::Duration::from_secs(20);
    let report = live::run(&config);
    let findings: Vec<_> = report.findings().collect();
    assert!(findings.is_empty(), "{findings:#?}");
    let [run] = &report.runs[..] else {
        panic!("one run")
    };
    assert_eq!(run.model_set.as_deref(), Some("fake/smart"));
    assert_eq!(run.harness_version.as_deref(), Some("1.0.0"));
    let [reply, file] = &run.turns[..] else {
        panic!("two turns")
    };
    assert_eq!(reply.text, "OK");
    assert_eq!(file.text, "chose allow");
    for turn in [reply, file] {
        assert_eq!(turn.stop_reason.as_deref(), Some("end_turn"));
        assert!(turn.first_chunk_ms.is_some() && turn.end_ms >= turn.first_chunk_ms);
    }
    assert_eq!((run.tool_calls, run.asks), (1, 1));
    assert_eq!(run.listed, Some(true));
    assert!(run.resumed);

    let mut list = fake_config(&home, "fake/smart");
    list.acp = Version::V1;
    let listed = live::list::run(&list);
    assert!(listed.findings.is_empty(), "{:#?}", listed.findings);
    assert!(listed.settled);
}

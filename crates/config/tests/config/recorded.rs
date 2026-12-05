//! The recorded answers, replayed (`fixtures/recorded.json`): on every file of the record this
//! crate refuses what the record refuses and reads what it reads, merges, resolves and edits to
//! the same values, and words an icon's problem the same. Each section counts its mismatches and
//! shows the first ones, so one run says how far the crate is from the record.

use std::sync::LazyLock;

use localixd_config::access::AccessConfig;
use localixd_config::daemon::{DaemonSettings, Link, LinkUrl, Tcp};
use localixd_config::harnesses::UserConfig;
use localixd_config::icon::check_icon;
use localixd_config::json::DevicesFile;
use localixd_config::merge::Sources;
use localixd_config::path::join;
use localixd_config::probe::version_in;
use localixd_config::resolve::resolve_harnesses;
use localixd_harness::definition::{HarnessDefinition, HttpsUrl};
use serde_json::{Value, json};

use super::replay::{apply, detected, installed, machine};
use super::support::merged;

static CASES: LazyLock<Value> = LazyLock::new(|| {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/recorded.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
});

fn cases(section: &str) -> &'static [Value] {
    CASES[section].as_array().unwrap()
}

/// Every case of a section checked; the section fails with its count of mismatches.
fn agree(section: &str, check: impl Fn(&Value) -> Option<String>) {
    let mismatches: Vec<String> = cases(section).iter().filter_map(&check).collect();
    let shown: Vec<&String> = mismatches.iter().take(5).collect();
    assert!(
        mismatches.is_empty(),
        "{section}: {} of {} cases differ from the record; the first:\n{shown:#?}",
        mismatches.len(),
        cases(section).len()
    );
}

/// The one difference this crate keeps on purpose (`localixd_harness::url`): a host outside ASCII,
/// which a browser runs through IDNA and this refuses. The record accepted, this crate refused,
/// and the text holds a character outside ASCII; nothing else is passed over.
fn known(text: &Value, recorded: &Value, rust: &Value) -> bool {
    recorded == &json!(true)
        && rust == &json!(false)
        && text.as_str().is_some_and(|text| !text.is_ascii())
}

/// As [`differ`], passing over the [`known`] difference: for the sections that hold URLs alone.
fn differ_url(what: &str, case: &Value, recorded: &Value, rust: &Value) -> Option<String> {
    if known(case, recorded, rust) {
        return None;
    }
    differ(what, case, recorded, rust)
}

fn differ(what: &str, case: &Value, recorded: &Value, rust: &Value) -> Option<String> {
    (recorded != rust).then(|| format!("{what} {case}\n  recorded: {recorded}\n  rust:     {rust}"))
}

#[test]
fn harnesses_toml_reads_merges_and_resolves_as_recorded() {
    let (installed, detected) = (installed(), detected());
    agree("harnesses", |case| {
        let parsed = UserConfig::parse(case["text"].as_str().unwrap());
        let ok = differ(
            "accepted",
            &case["text"],
            &case["ok"],
            &json!(parsed.is_ok()),
        );
        let (Ok(config), true) = (parsed, case["ok"] == json!(true)) else {
            return ok;
        };
        let default = json!(config.default_harness().map(ToString::to_string));
        let merged = merged(&config, &installed, &detected).map_or_else(
            |error| json!({ "error": error.to_string() }),
            |list| json!(list),
        );
        let sources = Sources {
            config: &config,
            installed: &installed,
            detected: &detected,
        };
        let facts = &CASES["machines"][usize::try_from(case["machine"].as_u64().unwrap()).unwrap()];
        let resolved = resolve_harnesses(sources, &machine(facts)).map_or_else(
            |error| json!({ "error": error.to_string() }),
            |list| {
                let mut list = json!(list);
                for each in list.as_array_mut().unwrap() {
                    let each = each.as_object_mut().unwrap();
                    each.remove("limits");
                    each.remove("subagents");
                }
                list
            },
        );
        differ("default", &case["text"], &case["default"], &default)
            .or_else(|| differ("merged", &case["text"], &case["merged"], &merged))
            .or_else(|| differ("resolved", &case["text"], &case["resolved"], &resolved))
    });
}

/// The second difference kept on purpose (`localixd_harness::rules::MetaPath`, 2026-11-28): a
/// `limits.at` outside `_meta`, which the record accepted and the daemon could never read, is
/// refused. The record accepted, this crate refused, and that is the only problem.
fn outside_meta(value: &Value, recorded: &Value, rust: Result<&HarnessDefinition, String>) -> bool {
    let at = &value["limits"]["at"];
    recorded == &json!(true)
        && at.is_array()
        && at[0] != json!("_meta")
        && rust.is_err_and(|error| error.contains("a path that begins with _meta"))
}

#[test]
fn a_definition_is_read_as_recorded() {
    agree("definitions", |case| {
        let read = serde_json::from_value::<HarnessDefinition>(case["value"].clone());
        let refused = read.as_ref().map_err(ToString::to_string);
        if outside_meta(&case["value"], &case["ok"], refused) {
            return None;
        }
        differ(
            "accepted",
            &case["value"],
            &case["ok"],
            &json!(read.is_ok()),
        )
        .or_else(|| {
            let read = read.ok()?;
            differ("read", &case["value"], &case["read"], &json!(read))
        })
    });
}

#[test]
fn access_toml_reads_and_edits_to_the_recorded_values() {
    agree("access", |case| {
        let text = case["text"].as_str().unwrap();
        let parsed = AccessConfig::parse(text);
        let ok = differ(
            "accepted",
            &case["text"],
            &case["ok"],
            &json!(parsed.is_ok()),
        );
        let (Ok(config), true) = (parsed, case["ok"] == json!(true)) else {
            return ok;
        };
        let edited = AccessConfig::edit(text, |config| apply(config, &case["change"])).unwrap();
        let meant = json!(AccessConfig::parse(&edited.text).unwrap());
        differ("read", &case["text"], &case["value"], &json!(config))
            .or_else(|| differ("edited", &case["text"], &case["meant"], &meant))
    });
}

/// Two more differences kept on purpose (LXD-031, 2026-12-05): `[listen] tcp` takes any IP
/// literal, so a host other machines reach, which the record refused, is read (protected mode
/// refuses it when `serve` starts); and a `127.` host that is no IP address (`127.999.0.1`),
/// which the record's pattern took and no socket can bind, is refused. Nothing else is passed
/// over: the record refused and the host is not loopback, or the record accepted and the port's
/// text alone is refused.
fn listen_host(text: &str, recorded: &Value, rust: Option<&DaemonSettings>) -> bool {
    let table: Option<toml::Table> = text.parse().ok();
    let tcp = table
        .as_ref()
        .and_then(|table| table.get("listen")?.get("tcp")?.as_str());
    match (recorded.as_bool(), rust, tcp) {
        (Some(false), Some(settings), Some(_)) => {
            settings.listen.tcp.is_some_and(|tcp| !tcp.is_loopback())
        }
        (Some(true), None, Some(tcp)) => tcp.starts_with("127.") && Tcp::try_from(tcp).is_err(),
        _ => false,
    }
}

#[test]
fn daemon_toml_reads_and_sets_its_link_as_recorded() {
    agree("daemon", |case| {
        let text = case["text"].as_str().unwrap();
        let parsed = DaemonSettings::parse(text);
        if listen_host(text, &case["ok"], parsed.as_ref().ok()) {
            return None;
        }
        // Its text holds no character outside ASCII but a link's host.
        let ok = differ_url(
            "accepted",
            &case["text"],
            &case["ok"],
            &json!(parsed.is_ok()),
        );
        let (Ok(settings), true) = (parsed, case["ok"] == json!(true)) else {
            return ok;
        };
        let link: Option<Link> = serde_json::from_value(case["link"].clone()).unwrap();
        let edited = DaemonSettings::edit_link(text, link.as_ref()).unwrap();
        let edited = json!(DaemonSettings::parse(&edited.text).unwrap());
        differ("read", &case["text"], &case["value"], &json!(settings))
            .or_else(|| differ("edited", &case["text"], &case["edited"], &edited))
    });
}

#[test]
fn a_url_is_a_link_or_a_page_exactly_when_the_record_says() {
    agree("urls", |case| {
        let text = case["text"].as_str().unwrap();
        differ_url(
            "link",
            &case["text"],
            &case["link"],
            &json!(LinkUrl::try_from(text).is_ok()),
        )
        .or_else(|| {
            differ_url(
                "page",
                &case["text"],
                &case["page"],
                &json!(HttpsUrl::try_from(text.to_owned()).is_ok()),
            )
        })
    });
}

#[test]
fn an_icon_is_refused_for_the_same_reason_in_the_same_words() {
    agree("icons", |case| {
        let problem = check_icon(case["icon"].as_str().unwrap())
            .err()
            .map(|p| p.to_string());
        differ("problem", &case["icon"], &case["problem"], &json!(problem))
    });
}

#[test]
fn paths_join_as_node_joins_them() {
    agree("paths", |case| {
        let parts: Vec<&str> = case["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        differ(
            "joined",
            &case["parts"],
            &case["joined"],
            &json!(join(&parts)),
        )
    });
}

#[test]
fn devices_json_is_refused_exactly_when_the_record_refuses_it() {
    agree("devices", |case| {
        let read = DevicesFile::parse(case["text"].as_str().unwrap());
        differ("accepted", &case["text"], &case["ok"], &json!(read.is_ok()))
    });
}

#[test]
fn a_version_is_read_from_what_a_command_printed_as_recorded() {
    agree("printed", |case| {
        let version = version_in(case["text"].as_str().unwrap(), 0).map(|v| v.to_string());
        differ("version", &case["text"], &case["version"], &json!(version))
    });
}

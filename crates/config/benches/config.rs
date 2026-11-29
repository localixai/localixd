//! The configuration's calls, with budgets (V7, test-criterion-bench): a call slower than its
//! budget fails `cargo bench -p localixd-config` (the gate is `localixd-bench`'s). The files are
//! a realistic home: `harnesses.toml` with four entries (an own agent, a change to an added one,
//! a hiding, an agent with its sessions folder), two installed harnesses and six found ones with
//! the registry's icons; `access.toml` written by hand with comments, two profiles
//! and twelve devices; `daemon.toml` with a port and a link.
//!
//! The budgets are what waits on each call, not the measurement. Reading every source, merging
//! and resolving runs at the daemon's start and on every change of a file in its home, and a
//! client's `_ai.localix/harnesses/list` after one waits on it: within a frame of the web (16 ms),
//! so 1 ms. The gate reads `access.toml` on each change too: 1 ms. An edit is a person's act
//! (`localixd devices`, a pairing, `localixd link`) waiting on one write: 5 ms. An icon of the
//! largest size the check takes is checked as a found harness is merged: 1 ms. Each budget is far
//! above what a laptop measures (the figures are said by the run), so it catches a regression of
//! kind (an icon scanned quadratically, a file parsed twice per entry), not noise.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Duration;

use localixd_bench::Bench;
use localixd_config::access::AccessConfig;
use localixd_config::daemon::{DaemonSettings, Link};
use localixd_config::harnesses::UserConfig;
use localixd_config::icon::check_icon;
use localixd_config::json::Installed;
use localixd_config::merge::Sources;
use localixd_config::resolve::{Machine, resolve_harnesses};
use localixd_contracts::access::Capability;
use localixd_contracts::ids::DeviceId;
use localixd_harness::definition::{HarnessDefinition, Version};

const FRAME: Duration = Duration::from_millis(1);
const EDIT: Duration = Duration::from_millis(5);

const HARNESSES: &str = r#"# My agents.
default = "example-agent"

[[harness]]
id = "my-agent"
name = "My agent"
argv = ["/opt/my-agent/bin/agent", "--acp"]
passEnv = ["MY_AGENT_*"]
requires = [{ command = "my-agent", tested = "1.4.0", install = "brew install my-agent" }]

[[harness]] # more of my own key
id = "example-agent"
extends = "example-agent"
env = { EXAMPLE_MAX_OUTPUT_TOKENS = "64000" }
passEnv = ["EXAMPLE_*", "AWS_*"]

[[harness]]
id = "other-agent"
disabled = true

[[harness]]
id = "local-model"
name = "Local model"
argv = ["local-model", "acp"]
sessionsAt = { env = "LOCAL_MODEL_HOME", home = "~/.local-model", under = "sessions" }
"#;

#[expect(
    clippy::panic,
    reason = "a bench cannot measure files that do not read"
)]
fn must<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("the bench's files failed: {error}"))
}

fn definition(value: serde_json::Value) -> HarnessDefinition {
    must(serde_json::from_value(value))
}

/// A 16x16 mark as the registry's icons are drawn, about a kilobyte.
const ICON: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">"#,
    r#"<path fill="currentColor" d="M8 0a8 8 0 1 0 0 16A8 8 0 0 0 8 0Zm0 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11Z"/>"#,
    r#"<path fill="currentColor" d="M5 7h6v2H5z M7 5h2v6H7z"/></svg>"#
);

/// Found harnesses as detection gives them: the registry's ids, each with its icon.
fn found() -> Vec<HarnessDefinition> {
    let ids = [
        "gemini",
        "github-copilot-cli",
        "opencode",
        "goose",
        "qwen-code",
        "kiro",
    ];
    ids.iter()
        .map(|id| {
            definition(serde_json::json!({
                "id": id, "name": id, "icon": ICON, "argv": [format!("/usr/local/bin/{id}"), "--acp"],
                "requires": [{ "command": format!("/usr/local/bin/{id}") }],
            }))
        })
        .collect()
}

fn installed() -> String {
    let added = ["example-agent", "other-agent"].map(|id| {
        definition(serde_json::json!({
            "id": id, "name": id,
            "argv": ["node", format!("/home/me/.localixd/agents/{id}/1.2.3/package/dist/index.js")],
            "requires": [{ "command": "node" }],
        }))
    });
    must(must(Installed::new(added.to_vec())).print())
}

fn access() -> String {
    let head = String::from(
        "# What my devices may do.\n[defaults]\npairing_profile = \"chat\"\nask_timeout_seconds = 120\n\n\
         [profiles.reviewer] # reads and approves\nextends = \"viewer\"\nallow = [\"sessions.approve\"]\n\n\
         [profiles.ci]\nextends = \"chat\"\ndeny = [\"files.write\", \"git.write\"]\nfolders = [\"~/ci\"]\n",
    );
    (0..12).fold(head, |text, n| {
        let month = 1 + n % 9;
        format!(
            "{text}\n# device {n}\n[devices.web-{n:04x}] # a browser\nname = \"Browser {n}\"\n\
             profile = \"chat\"\nallow = [\"sessions.configure\", \"usage.read\"] # models too\n\
             folders = [\"~/code\", \"~/work/{n}\"]\nexpires = \"2027-0{month}-01\"\n"
        )
    })
}

fn machine() -> Machine {
    let env = [
        ("PATH", "/usr/local/bin:/usr/bin:/bin"),
        ("HOME", "/home/me"),
        ("LANG", "en_US.UTF-8"),
    ];
    let found = ["node", "my-agent", "local-model", "/usr/local/bin/gemini"];
    let mut versions = BTreeMap::new();
    for (path, version) in [
        ("/usr/local/bin/node", "24.11.0"),
        ("/usr/local/bin/my-agent", "1.3.9"),
    ] {
        versions.insert(
            (path.to_owned(), vec!["--version".to_owned()]),
            must(Version::try_from(version)),
        );
    }
    Machine {
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        found: found
            .iter()
            .map(|command| {
                (
                    (*command).to_owned(),
                    format!(
                        "/usr/local/bin/{}",
                        command.trim_start_matches("/usr/local/bin/")
                    ),
                )
            })
            .collect(),
        versions,
    }
}

fn main() -> ExitCode {
    let mut bench = Bench::from_args();
    let (installed, found, access, machine) = (installed(), found(), access(), machine());
    bench.measure("every source read, merged and resolved", FRAME, || {
        let config = must(UserConfig::parse(black_box(HARNESSES)));
        let installed = must(Installed::parse(black_box(&installed)));
        let sources = Sources {
            config: &config,
            installed: installed.definitions(),
            detected: &found,
        };
        black_box(must(resolve_harnesses(sources, &machine)));
    });
    bench.measure("access.toml read", FRAME, || {
        black_box(must(AccessConfig::parse(black_box(&access))));
    });
    let phone = must(DeviceId::try_from("web-0003".to_owned()));
    bench.measure("access.toml: one device edited in place", EDIT, || {
        let edited = must(AccessConfig::edit(black_box(&access), |config| {
            if let Some(device) = config.devices.get_mut(&phone) {
                device.deny = Some(vec![Capability::GitWrite]);
            }
        }));
        black_box(edited);
    });
    let daemon = "# where serve listens\n[listen]\ntcp = \"127.0.0.1:7787\" # browsers\n\n[link]\nurl = \"wss://a.example/l\"\n";
    let link = Link {
        url: must("wss://remote.example.com/daemon/link".try_into()),
    };
    bench.measure("daemon.toml: the link set in place", EDIT, || {
        black_box(must(DaemonSettings::edit_link(
            black_box(daemon),
            Some(&link),
        )));
    });
    let largest = format!(
        "<svg>{}</svg>",
        "<path d=\"M0 0h16v16z\" fill=\"currentColor\"/>".repeat(370)
    );
    bench.measure("an icon of 16 KiB checked", FRAME, || {
        black_box(check_icon(black_box(&largest)).is_ok());
    });
    bench.finish()
}

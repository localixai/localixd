//! The command lines of the CLI conformance (`tests/cli.rs`): each case a fresh daemon folder,
//! files put in it, then its steps run one after another on that folder.

use std::path::Path;

/// One case.
pub(crate) struct Case {
    /// Its trace's name.
    pub(crate) name: &'static str,
    /// What its folder holds before the first step.
    pub(crate) setup: fn(&Path),
    /// The command lines, in order.
    pub(crate) steps: &'static [&'static [&'static str]],
}

fn nothing(_: &Path) {}

fn write(home: &Path, name: &str, text: &str) {
    std::fs::write(home.join(name), text).unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// A port set, so a program's token says where it connects; an `access.log` and one moved
/// aside, with a line cut by a crash.
fn logged(home: &Path) {
    write(home, "daemon.toml", "[listen]\ntcp = \"127.0.0.1:7787\"\n");
    write(
        home,
        "access.log.1",
        "{\"at\":\"2025-01-01T00:00:00.000Z\",\"event\":\"connect\",\"device\":\"ci\",\"via\":\"tcp\"}\n\
         {\"at\":\"2025-01-01T00:00:01.000Z\",\"ev",
    );
    write(
        home,
        "access.log",
        "\n{\"at\":\"2025-01-02T00:00:00.000Z\",\"event\":\"refused\",\"via\":\"tcp\",\"status\":401,\"reason\":\"bad token\"}\n\
         {\"at\":\"2025-01-03T00:00:00.000Z\",\"event\":\"connect\",\"device\":\"local\",\"via\":\"socket\"}\n\
         {\"at\":\"2025-01-04T00:00:00.000Z\",\"event\":\"paired\",\"device\":\"web-0a1b2c3d\",\"via\":\"link\",\"reason\":\"invited by local\"}\n\
         {\"at\":\"2025-01-05T00:00:00.000Z\",\"event\":\"connect\",\"device\":\"ci\",\"via\":\"tcp\"}\n\
         {\"at\":\"2025-01-06T00:00:00.000Z\",\"event\":\"revoked\",\"device\":\"ci\",\"reason\":\"1 connection(s) closed\"}\n",
    );
}

/// Every help, the version, and every usage error commander says.
pub(crate) const CASES: &[Case] = &[
    Case {
        name: "cli_help",
        setup: nothing,
        steps: &[
            &[],
            &["--help"],
            &["-h"],
            &["help"],
            &["help", "devices"],
            &["help", "harness"],
            &["help", "nope"],
            &["help", "help"],
            &["nope", "--help"],
            &["serve", "--help"],
            &["acp", "--help"],
            &["harnesses", "--help"],
            &["harness"],
            &["harness", "--help"],
            &["harness", "check", "--help"],
            &["harness", "available", "-h"],
            &["harness", "add", "--help"],
            &["harness", "remove", "--help"],
            &["harness", "help", "add"],
            &["devices"],
            &["devices", "--help"],
            &["devices", "help"],
            &["devices", "help", "list"],
            &["devices", "help", "nope"],
            &["devices", "list", "--help"],
            &["devices", "show", "--help"],
            &["devices", "add", "--help"],
            &["devices", "set", "--help"],
            &["devices", "allow", "--help"],
            &["devices", "ask", "--help"],
            &["devices", "deny", "--help"],
            &["devices", "revoke", "--help"],
            &["devices", "log", "--help"],
            &["link", "--help"],
            &["identity", "--help"],
            &["unlink", "--help"],
            &["licenses", "--help"],
        ],
    },
    Case {
        name: "cli_version_and_usage",
        setup: nothing,
        steps: &[
            &["--version"],
            &["-v"],
            &["-vx"],
            &["serve", "-v"],
            &["devices", "list", "--version"],
            &["nope"],
            &["sevre"],
            &["harnes"],
            &["devics", "list"],
            &["--nope"],
            &["--hep"],
            &["-hv"],
            &["serve", "extra"],
            &["serve", "a", "b"],
            &["serve", "--listen"],
            &["serve", "--listen", "example.com:80"],
            &["serve", "--allow", "10.0.0.5,192.168.1.5/24"],
            &["serve", "--insecure=yes"],
            &["harness", "check"],
            &["harness", "nope"],
            &["harness", "add", "a", "--forse"],
            &["devices", "--json"],
            &["devices", "list", "--jsn"],
            &["devices", "list", "--json=x"],
            &["devices", "allow", "x"],
            &["devices", "add", "--profile"],
            &["devices", "add", "a", "b"],
            &["devices", "show"],
            &["link"],
            &["link", "a", "b"],
            &["link", "--service"],
        ],
    },
    Case {
        name: "cli_devices",
        setup: nothing,
        steps: &[
            &["devices", "list"],
            &["devices", "list", "--json"],
            &["devices", "add", "--token"],
            &["devices", "add", "", "--token"],
            &[
                "devices",
                "add",
                "My CI box",
                "--token",
                "--profile",
                "nope",
            ],
            &[
                "devices",
                "add",
                "My CI box",
                "--token",
                "--folders",
                "/abs, ./rel ,,/x/../y",
                "--harnesses",
                "codex",
                "--expires",
                "2099-01-01",
            ],
            &["devices", "add", "My CI box", "--token", "--profile=viewer"],
            &["devices", "show", "my-ci-box"],
            &["devices", "show", "my-ci-box-2"],
            &["devices", "show", "local"],
            &["devices", "show", "nope"],
            &["devices", "show", "-5"],
            &[
                "devices",
                "set",
                "my-ci-box",
                "--name",
                "CI",
                "--profile",
                "full",
                "--expires",
                "never",
            ],
            &["devices", "allow", "my-ci-box", "files.write", "git.write"],
            &["devices", "deny", "my-ci-box", "files.write", "files.write"],
            &["devices", "ask", "my-ci-box", "devices.manage", "git.write"],
            &[
                "devices",
                "ask",
                "my-ci-box",
                "bogus",
                "files.read",
                "worse",
            ],
            &["devices", "ask", "nope", "files.read"],
            &["devices", "allow", "local", "files.read"],
            &["devices", "set", "nope", "--name", "x"],
            &["devices", "set", "my-ci-box", "--profile", "nope"],
            &["devices", "set", "my-ci-box-2", "--expires", "2000-01-01"],
            &["devices", "show", "my-ci-box"],
            &["devices", "show", "my-ci-box-2"],
            &["devices", "show", "local"],
            &["devices", "list"],
            &["devices", "list", "--json"],
            &["devices", "log"],
            &["devices", "revoke", "my-ci-box"],
            &["devices", "revoke", "my-ci-box"],
            &["devices", "revoke", "local"],
            &["devices", "add"],
            &["devices", "list"],
        ],
    },
    Case {
        name: "cli_devices_log",
        setup: logged,
        steps: &[
            &["devices", "log"],
            &["devices", "log", "ci"],
            &["devices", "log", "nobody"],
            &["devices", "add", "ci", "--token", "--profile", "viewer"],
            &["devices", "list"],
            &["devices", "list", "--json"],
        ],
    },
    Case {
        name: "cli_link_unlinked",
        setup: nothing,
        steps: &[
            &["identity"],
            &["link", "--status"],
            &["unlink"],
            &["link", "not-a-code", "--service", "https://remote.example"],
        ],
    },
];

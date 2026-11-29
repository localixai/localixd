//! The `devices` group.

use super::super::Command;
use super::super::given::Given;
use super::{Arg, Opt, Spec, arg, flag, leaf, valued};
use crate::devices_command::{DevicesCommand, RuleList};

const ID: Arg = arg("id", true, "a device id");
const PROFILE: Opt = valued(
    "--profile <profile>",
    "--profile",
    "owner, full, chat, approver, viewer, or one of yours",
);
const FOLDERS: Opt = valued(
    "--folders <list>",
    "--folders",
    "folders it is limited to, comma separated",
);
const HARNESSES: Opt = valued(
    "--harnesses <list>",
    "--harnesses",
    "agents it is limited to, comma separated",
);
const CAPABILITIES: [Arg; 2] = [
    ID,
    Arg {
        name: "capability",
        required: true,
        variadic: true,
        description: "capabilities, as localixd devices show lists them",
    },
];

fn rule(given: &Given, list: RuleList) -> Command {
    Command::Devices(DevicesCommand::Rule {
        id: given.must(0),
        list,
        capabilities: given.args.iter().skip(1).cloned().collect(),
    })
}

pub(super) const DEVICES: Spec = Spec {
    name: "devices",
    description: "the devices that may connect and what each may do (access.toml)",
    args: &[],
    options: &[],
    commands: &[
        leaf(
            "list",
            "every device: id, name, profile, expiry, tokens, a browser's key, last seen",
            &[],
            &[flag("--json", "as JSON")],
            |given| {
                Command::Devices(DevicesCommand::List {
                    json: given.flag("--json"),
                })
            },
        ),
        leaf(
            "show",
            "what a device may do now, every capability decided",
            &[ID],
            &[],
            |given| Command::Devices(DevicesCommand::Show { id: given.must(0) }),
        ),
        leaf(
            "add",
            "add a browser: a one-time code to type in the service it reaches you through (the \
             running localixd holds it ten minutes); with --token, a program on the TCP port, its token shown once",
            &[arg("name", false, "what to call it (needed with --token)")],
            &[
                flag("--token", "a program with a token, not a browser"),
                PROFILE,
                FOLDERS,
                HARNESSES,
                valued(
                    "--expires <date>",
                    "--expires",
                    "the last day it may connect (YYYY-MM-DD)",
                ),
            ],
            |given| {
                Command::Devices(DevicesCommand::Add {
                    name: given.arg(0),
                    token: given.flag("--token"),
                    changes: given.changes(),
                })
            },
        ),
        leaf(
            "set",
            "change a device's name, profile, folders, agents or expiry",
            &[ID],
            &[
                valued("--name <name>", "--name", "what to call it"),
                valued("--profile <profile>", "--profile", "its profile"),
                FOLDERS,
                HARNESSES,
                valued(
                    "--expires <date>",
                    "--expires",
                    "the last day it may connect, or never",
                ),
            ],
            |given| {
                Command::Devices(DevicesCommand::Set {
                    id: given.must(0),
                    changes: given.changes(),
                })
            },
        ),
        leaf(
            "allow",
            "allow it: capabilities for one device, over its profile",
            &CAPABILITIES,
            &[],
            |given| rule(&given, RuleList::Allow),
        ),
        leaf(
            "ask",
            "ask the owner first: capabilities for one device, over its profile",
            &CAPABILITIES,
            &[],
            |given| rule(&given, RuleList::Ask),
        ),
        leaf(
            "deny",
            "refuse it: capabilities for one device, over its profile",
            &CAPABILITIES,
            &[],
            |given| rule(&given, RuleList::Deny),
        ),
        leaf(
            "revoke",
            "remove a device, its tokens and its browser key; a running localixd closes its \
             connections",
            &[ID],
            &[],
            |given| Command::Devices(DevicesCommand::Revoke { id: given.must(0) }),
        ),
        leaf(
            "log",
            "connections, refusals and revokes, oldest first",
            &[arg("id", false, "only this device")],
            &[],
            |given| Command::Devices(DevicesCommand::Log { id: given.arg(0) }),
        ),
    ],
    run: None,
};

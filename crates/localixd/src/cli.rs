//! The command line: its commands, options, help, errors and exit codes, held by `tests/cli.rs` to
//! recorded traces (V3). A usage error is said on stderr with exit 2, help and the version on
//! stdout with 0. The line is read as commander reads it ([`parse`], over the commands as data in
//! [`spec`]); what each command prints is its own module's.

mod given;
pub(crate) mod help;
mod parse;
mod spec;
mod suggest;

use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;

use localixd_config::daemon::ListenFlags;

use crate::devices_command::DevicesCommand;
use crate::link_command::LinkCommand;
use parse::Outcome;

/// A command line as a command to run.
#[derive(Debug)]
pub enum Command {
    /// `serve [--listen] [--allow] [--origin] [--insecure]`.
    Serve(ServeFlags),
    /// `acp [--embedded]`.
    Acp {
        /// Serve in this process even when `localixd serve` runs.
        embedded: bool,
    },
    /// `stop`.
    Stop,
    /// `harnesses [--json]`.
    Harnesses {
        /// As JSON.
        json: bool,
    },
    /// The `harness` group.
    Harness(Harness),
    /// `link`, `identity`, `unlink`.
    Link(LinkCommand),
    /// The `devices` group.
    Devices(DevicesCommand),
    /// `licenses`.
    Licenses,
}

/// `serve`'s flags as the command line gave them, each over its key in `daemon.toml`'s
/// `[listen]`; read into the settings' types before the daemon starts (`spec::serve`).
#[derive(Debug, Default)]
pub struct ServeFlags {
    /// `--listen <host:port>`.
    pub listen: Option<String>,
    /// `--allow <list>`, its items.
    pub allow: Option<Vec<String>>,
    /// `--origin <list>`, its items.
    pub origin: Option<Vec<String>>,
    /// `--insecure`.
    pub insecure: bool,
}

/// The `harness` group: `check` (`check.rs`), `available`, `add`, `remove` (`added.rs`).
#[derive(Debug)]
pub enum Harness {
    /// Start one, make a session, close it; say how it went.
    Check {
        /// An agent id, as `localixd harnesses` lists it.
        id: String,
    },
    /// The agents the ACP registry lists, and how each would run here.
    Available,
    /// Add one of the registry agents.
    Add {
        /// Its id in the registry.
        id: String,
        /// Install it again.
        force: bool,
    },
    /// Take an added agent away, with its download.
    Remove {
        /// An added agent id.
        id: String,
    },
}

/// The version `-v` prints: this crate's version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Writes `text` whole to stdout or stderr; nothing more can be said when it is gone, and the
/// exit code still says how the run ended.
fn write(error: bool, text: &str) {
    let written = if error {
        std::io::stderr().write_all(text.as_bytes())
    } else {
        std::io::stdout().write_all(text.as_bytes())
    };
    drop(written);
}

/// Runs the command line `args` names (the program's name first) and gives its exit code.
pub fn run(args: impl IntoIterator<Item = impl Into<OsString>>) -> ExitCode {
    let args: Vec<String> = args
        .into_iter()
        .skip(1)
        .map(|arg| arg.into().to_string_lossy().into_owned())
        .collect();
    match parse::parse(&spec::ROOT, args) {
        Outcome::Run(command) => dispatch(*command),
        Outcome::Version => {
            write(false, &format!("{VERSION}\n"));
            ExitCode::SUCCESS
        }
        Outcome::Usage(said) => {
            write(true, &format!("{said}\n"));
            ExitCode::from(2)
        }
        Outcome::Help { path, error } => {
            let mut text = help::format(&path, help::width(error));
            // The root's footer, after its help only (commander's `afterHelp` on the root).
            if path.len() == 1 {
                text.push_str(spec::FOOTER);
                text.push('\n');
            }
            write(error, &text);
            // Help asked for is an answer; a group named without a command is a usage error.
            if error {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}

fn dispatch(command: Command) -> ExitCode {
    match command {
        Command::Serve(flags) => match spec::serve::read(flags) {
            Ok(flags) => crate::serve::run(crate::serve::Mode::Serve, &flags),
            // commander's exit for an option argument its parser refused.
            Err(said) => {
                write(true, &format!("{said}\n"));
                ExitCode::from(1)
            }
        },
        Command::Acp { embedded } => {
            let mode = if embedded {
                crate::serve::Mode::Embedded
            } else {
                crate::serve::Mode::Acp
            };
            crate::serve::run(mode, &ListenFlags::default())
        }
        Command::Stop => crate::stop::run(),
        Command::Harnesses { json } => crate::listing::run(json),
        Command::Harness(Harness::Check { id }) => crate::check::run(&id),
        Command::Harness(Harness::Available) => crate::added::run(&crate::added::Added::Available),
        Command::Harness(Harness::Add { id, force }) => {
            crate::added::run(&crate::added::Added::Add { id, force })
        }
        Command::Harness(Harness::Remove { id }) => {
            crate::added::run(&crate::added::Added::Remove { id })
        }
        Command::Link(link) => crate::link_command::run(link),
        Command::Devices(devices) => crate::devices_command::run(devices),
        Command::Licenses => {
            write(false, crate::licenses::NOTICES);
            ExitCode::SUCCESS
        }
    }
}

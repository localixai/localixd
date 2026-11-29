//! How to run a harness, as configuration states it: literal argv, never a shell; the environment
//! it is given and may see; the commands it needs installed; how the core reads its updates. Every
//! field takes exactly what the contract's schema takes, and an unknown key is refused
//! (serde-deny-unknown-fields), so a value of this type is a valid definition wherever it came
//! from: `harnesses.toml`, `harnesses.installed.json` or the registry.
//!
//! The type is the contract the core, the registry and the configuration share. It lives here
//! until the wave that gives the core harnesses (plan, wave 3) moves it into `localixd-contracts`
//! unchanged; it depends on nothing but `serde` and the contract's ids for that reason.

use std::collections::BTreeMap;

use localixd_contracts::ids::HarnessId;
use serde::{Deserialize, Serialize};

use crate::rules::{Bounded, LimitRules, SubagentRules};
use crate::text::{TextError, present};

mod texts;

pub use texts::{
    Arg, Description, EnvName, EnvPattern, Filled, FolderVariable, HttpsUrl, Icon, Line, Mode,
    Name, Version,
};

/// A harness's literal argv: at least one argument, the command an absolute path or a bare name
/// looked up on PATH (a relative path would run whatever sits at it under the daemon's folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Arg>", into = "Vec<Arg>")]
pub struct Argv(Vec<Arg>);

impl Argv {
    /// The arguments, the command first.
    #[must_use]
    pub fn args(&self) -> &[Arg] {
        &self.0
    }
}

impl TryFrom<Vec<Arg>> for Argv {
    type Error = TextError;

    fn try_from(args: Vec<Arg>) -> Result<Self, Self::Error> {
        let Some(command) = args.first() else {
            return Err(TextError {
                what: "an argv of at least one argument",
                value: String::new(),
            });
        };
        let command = command.as_str();
        if command.starts_with('/') || !command.contains('/') {
            Ok(Self(args))
        } else {
            Err(TextError {
                what: "argv[0] must be an absolute path or a bare command name, not a relative path",
                value: command.to_owned(),
            })
        }
    }
}

impl From<Argv> for Vec<Arg> {
    fn from(argv: Argv) -> Self {
        argv.0
    }
}

/// A command a harness needs installed, with the version it was tested against and lines a
/// person may copy. The daemon only shows them; it never runs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Requirement {
    /// The command, a bare name or an absolute path.
    pub command: Filled,
    /// The arguments that make it print its version (`--version` when absent).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub version_args: Option<Vec<String>>,
    /// The version it was tested against.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tested: Option<Version>,
    /// How to install it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub install: Option<Line>,
    /// How to upgrade it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub upgrade: Option<Line>,
    /// A page that says more.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub url: Option<HttpsUrl>,
}

/// Where a harness keeps its sessions: the folder `env` names when set, else `home` (`~` the
/// person's home), then `under` inside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionsAt {
    /// The variable that names the folder.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub env: Option<FolderVariable>,
    /// The folder otherwise.
    pub home: Filled,
    /// The folder inside it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub under: Option<Filled>,
}

/// How to run one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HarnessDefinition {
    /// Its id.
    pub id: HarnessId,
    /// Its name.
    pub name: Name,
    /// What it is.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<Description>,
    /// Its icon.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Icon>,
    /// Its literal argv.
    pub argv: Argv,
    /// Variables set for it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub env: Option<BTreeMap<EnvName, String>>,
    /// Variables of the daemon's environment it may see, beyond the base.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pass_env: Option<Vec<EnvPattern>>,
    /// Variables that receive the absolute path of a command found on PATH.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bind: Option<BTreeMap<EnvName, Filled>>,
    /// The commands it needs installed.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub requires: Option<Vec<Requirement>>,
    /// The registry's ids it stands for: an agent found under one of them is this harness.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub covers: Option<Vec<HarnessId>>,
    /// How it marks its subagents' work.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub subagents: Option<SubagentRules>,
    /// How it says a plan window's use.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub limits: Option<LimitRules>,
    /// The values of its `mode` option under which it acts without asking: at most 50.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub unguarded_modes: Option<Bounded<Mode, 0, 50>>,
    /// Where it keeps its sessions on the machine.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub sessions_at: Option<SessionsAt>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Result<Argv, TextError> {
        Argv::try_from(
            args.iter()
                .map(|arg| Arg::try_from(*arg))
                .collect::<Result<Vec<_>, _>>()?,
        )
    }

    #[test]
    fn argv_runs_an_absolute_path_or_a_bare_command_never_a_relative_path() {
        for command in ["/usr/local/bin/agent", "agent", "my-agent.sh"] {
            assert!(argv(&[command, "./arg"]).is_ok(), "{command}");
        }
        for command in ["./agent", "bin/agent", "../agent", "a/"] {
            let error = argv(&[command]).unwrap_err();
            assert!(
                error.what.starts_with("argv[0] must be an absolute path"),
                "{command}"
            );
        }
        assert!(argv(&[]).is_err());
        assert!(argv(&[""]).is_err());
    }

    #[test]
    fn an_environment_name_is_capitals_digits_and_underscores() {
        for name in ["lower", "1ST", "A-B", "A B", ""] {
            assert!(EnvName::try_from(name).is_err(), "{name}");
        }
        assert!(EnvName::try_from("_A1").is_ok());
        assert!(EnvPattern::try_from("MY_AGENT_*").is_ok());
        assert!(EnvPattern::try_from("*").is_err());
        assert!(EnvPattern::try_from("A**").is_err());
        assert!(FolderVariable::try_from("_A").is_err());
    }

    #[test]
    fn a_page_is_https_and_kept_as_zod_returns_it() {
        let url = HttpsUrl::try_from(" https://exa\tmple.com/x ".to_owned()).unwrap();
        assert_eq!(url.as_str(), "https://example.com/x");
        assert!(HttpsUrl::try_from("http://example.com".to_owned()).is_err());
        assert!(HttpsUrl::try_from(format!("https://e.x/{}", "a".repeat(2000))).is_err());
    }

    #[test]
    fn a_version_is_three_parts_of_digits() {
        assert!(Version::try_from("2.1.330").is_ok());
        for bad in ["2.1", "2.1.3.4", "v2.1.3", "2..3", "２.1.3"] {
            assert!(Version::try_from(bad).is_err(), "{bad}");
        }
    }
}

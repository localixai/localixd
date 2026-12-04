//! The person's own harnesses, `harnesses.toml` in the daemon's home. An entry is a whole
//! definition, or `extends` a harness to change some of it, or `disabled` hides one. Unknown keys
//! are errors, so a typo is said, not ignored (serde-deny-unknown-fields), and one id has at most
//! one entry. A whole definition is also written and taken out by the daemon when a client asks
//! (`defined`), the rest of the file as the person wrote it.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ids::HarnessId;
use localixd_harness::definition::{
    Argv, Description, EnvName, EnvPattern, Filled, HarnessDefinition, Icon, Mode, Name,
    Requirement, SessionsAt,
};
use localixd_harness::rules::{Bounded, LimitRules, SubagentRules};
use localixd_harness::text::present;
use serde::{Deserialize, Serialize};

use crate::error::ConfigError;

mod defined;

pub use defined::EntryEditError;

/// A change to a harness another source gives: every field of a definition optional, beside the
/// id it makes and the id it `extends` (the same id changes that harness in place).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[expect(
    missing_docs,
    reason = "each field is the definition's field of the same name"
)]
pub struct Change {
    pub id: HarnessId,
    pub extends: HarnessId,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<Name>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<Description>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Icon>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub argv: Option<Argv>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub env: Option<BTreeMap<EnvName, String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pass_env: Option<Vec<EnvPattern>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bind: Option<BTreeMap<EnvName, Filled>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub requires: Option<Vec<Requirement>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub covers: Option<Vec<HarnessId>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub subagents: Option<SubagentRules>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub limits: Option<LimitRules>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub unguarded_modes: Option<Bounded<Mode, 0, 50>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub sessions_at: Option<SessionsAt>,
}

impl Change {
    /// `base` with this change made: each field it sets replaces the base's, the environment is
    /// the base's with this one's over it, and the id is this one's.
    #[must_use]
    pub fn applied_to(&self, base: &HarnessDefinition) -> HarnessDefinition {
        let Self {
            id,
            extends: _,
            name,
            description,
            icon,
            argv,
            env,
            pass_env,
            bind,
            requires,
            covers,
            subagents,
            limits,
            unguarded_modes,
            sessions_at,
        } = self.clone();
        let mut merged_env = base.env.clone().unwrap_or_default();
        merged_env.extend(env.unwrap_or_default());
        HarnessDefinition {
            id,
            name: name.unwrap_or_else(|| base.name.clone()),
            description: description.or_else(|| base.description.clone()),
            icon: icon.or_else(|| base.icon.clone()),
            argv: argv.unwrap_or_else(|| base.argv.clone()),
            env: Some(merged_env),
            pass_env: pass_env.or_else(|| base.pass_env.clone()),
            bind: bind.or_else(|| base.bind.clone()),
            requires: requires.or_else(|| base.requires.clone()),
            covers: covers.or_else(|| base.covers.clone()),
            subagents: subagents.or_else(|| base.subagents.clone()),
            limits: limits.or_else(|| base.limits.clone()),
            unguarded_modes: unguarded_modes.or_else(|| base.unguarded_modes.clone()),
            sessions_at: sessions_at.or_else(|| base.sessions_at.clone()),
        }
    }
}

/// `disabled = true`: the harness of this id is hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disabled {
    id: HarnessId,
    disabled: True,
}

/// `true`, the only value `disabled` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
struct True;

impl TryFrom<bool> for True {
    type Error = &'static str;

    fn try_from(value: bool) -> Result<Self, Self::Error> {
        value.then_some(Self).ok_or("disabled takes only true")
    }
}

impl From<True> for bool {
    fn from(_: True) -> Self {
        true
    }
}

/// One `[[harness]]` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// `disabled = true`: hides the harness of this id.
    Disabled(HarnessId),
    /// `extends`: changes a harness of another source.
    Change(Box<Change>),
    /// A whole definition of the person's own.
    Define(Box<HarnessDefinition>),
}

impl Entry {
    /// The id the entry is about.
    #[must_use]
    pub fn id(&self) -> &HarnessId {
        match self {
            Self::Disabled(id) => id,
            Self::Change(change) => &change.id,
            Self::Define(definition) => &definition.id,
        }
    }

    /// Which of the three it is.
    #[must_use]
    pub const fn kind(&self) -> EntryKind {
        match self {
            Self::Disabled(_) => EntryKind::Disabled,
            Self::Change(_) => EntryKind::Change,
            Self::Define(_) => EntryKind::Define,
        }
    }

    /// Reads one entry: `disabled` makes it a hiding, `extends` a change, anything else a whole
    /// definition, each held to its own keys (the zod union's members, which no table can be two
    /// of).
    fn read(table: toml::Table) -> Result<Self, toml::de::Error> {
        let kind = (
            table.contains_key("disabled"),
            table.contains_key("extends"),
        );
        let value = toml::Value::Table(table);
        Ok(match kind {
            (true, _) => Self::Disabled(value.try_into::<Disabled>()?.id),
            (false, true) => Self::Change(Box::new(value.try_into()?)),
            (false, false) => Self::Define(Box::new(value.try_into()?)),
        })
    }
}

/// Which of the three an entry is: the daemon writes and removes only a whole definition (a
/// client's `harnesses/add` with a command, `harnesses/remove`); a change or a hiding is the
/// person's alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// `disabled = true`.
    Disabled,
    /// `extends`.
    Change,
    /// A whole definition.
    Define,
}

impl std::fmt::Display for EntryKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Disabled => "a `disabled` entry",
            Self::Change => "an `extends` entry",
            Self::Define => "a whole definition",
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(default, deserialize_with = "present")]
    default: Option<HarnessId>,
    #[serde(default)]
    harness: Vec<toml::Table>,
}

/// What `harnesses.toml` says: the default harness, and one entry per id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserConfig {
    default: Option<HarnessId>,
    entries: Vec<Entry>,
}

impl UserConfig {
    /// The harness a new session runs in when a client names none.
    #[must_use]
    pub fn default_harness(&self) -> Option<&HarnessId> {
        self.default.as_ref()
    }

    /// The entries, in the file's order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry of `id`, when the file has one.
    #[must_use]
    pub fn entry(&self, id: &HarnessId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id() == id)
    }

    /// Reads `harnesses.toml`; an absent file is the empty text, which says nothing.
    ///
    /// # Errors
    /// [`ConfigError::Toml`] for text that is not TOML or a key or value the file does not take,
    /// [`ConfigError::Entry`] for an entry that is none of the three, [`ConfigError::Twice`] for
    /// an id listed twice.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let raw: Raw = toml::from_str(text)?;
        let mut seen = BTreeSet::new();
        let mut entries = Vec::with_capacity(raw.harness.len());
        for (index, table) in raw.harness.into_iter().enumerate() {
            let entry = Entry::read(table).map_err(|cause| ConfigError::Entry { index, cause })?;
            if !seen.insert(entry.id().clone()) {
                return Err(ConfigError::Twice(entry.id().clone()));
            }
            entries.push(entry);
        }
        Ok(Self {
            default: raw.default,
            entries,
        })
    }
}

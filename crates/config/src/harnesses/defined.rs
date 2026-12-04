//! A whole definition written into `harnesses.toml` or taken out of it, as a client asks
//! (`_ai.localix/harnesses/add` with a command, `harnesses/remove`). Only a whole definition is
//! the daemon's to write or remove: an `extends` or `disabled` entry is the person's alone. The
//! edit keeps every other byte of the text, and one that does not read back as meant is refused,
//! never written afresh: the file is the person's, with comments a fresh copy would lose.

use localixd_contracts::ids::HarnessId;
use localixd_harness::definition::HarnessDefinition;

use super::{Entry, EntryKind, UserConfig};
use crate::edit::{Doc, Fields, fields_of};
use crate::error::ConfigError;

/// The array of tables the entries are.
const ENTRIES: &str = "harness";

/// A definition's keys in the order they are written.
const ORDER: &[&str] = &[
    "id",
    "name",
    "description",
    "icon",
    "argv",
    "env",
    "passEnv",
    "bind",
    "requires",
    "covers",
    "subagents",
    "limits",
    "unguardedModes",
    "sessionsAt",
];

/// Why an entry was not written or removed.
#[derive(Debug, thiserror::Error)]
pub enum EntryEditError {
    /// The text is not a valid `harnesses.toml`: nothing is written.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The id has an entry already, which is not replaced: a change or a hiding never is, a
    /// whole definition only when asked.
    #[error("{id} is {kind} of harnesses.toml already")]
    Taken {
        /// The id.
        id: HarnessId,
        /// The entry it has.
        kind: EntryKind,
    },
    /// The id's entry is not a whole definition, so it is not the daemon's to remove.
    #[error("{id} is {kind} of harnesses.toml: only a person edits it, in the file")]
    NotWhole {
        /// The id.
        id: HarnessId,
        /// The entry it has.
        kind: EntryKind,
    },
    /// The file has no entry of the id.
    #[error("harnesses.toml has no entry {0}")]
    Absent(HarnessId),
    /// The edit could not be made in the person's text so that it reads back as meant.
    #[error("harnesses.toml could not be edited in place; edit it by hand")]
    Unplaced,
}

impl UserConfig {
    /// `text` with `definition` as a whole entry: after every other one, or in place of the whole
    /// definition of its id when `replace`.
    ///
    /// # Errors
    /// [`EntryEditError::Config`] for a text that is not a valid file, [`EntryEditError::Taken`]
    /// for an id with an entry not to be replaced, [`EntryEditError::Unplaced`] for an edit that
    /// does not read back as meant.
    pub fn with_defined(
        text: &str,
        definition: &HarnessDefinition,
        replace: bool,
    ) -> Result<String, EntryEditError> {
        let before = Self::parse(text)?;
        let after = fields(definition)?;
        let mut meant = before.clone();
        let entry = Entry::Define(Box::new(definition.clone()));
        let mut doc = Doc::parse(text).map_err(|_unparsed| EntryEditError::Unplaced)?;
        let placed = match found(&before, &definition.id) {
            Some((at, Entry::Define(old))) if replace => {
                let before = fields(old)?;
                if let Some(slot) = meant.entries.get_mut(at) {
                    *slot = entry;
                }
                doc.edit_entry(ENTRIES, at, &before, &after)
            }
            Some((_, old)) => {
                return Err(EntryEditError::Taken {
                    id: definition.id.clone(),
                    kind: old.kind(),
                });
            }
            None => {
                meant.entries.push(entry);
                doc.push_entry(ENTRIES, &after)
            }
        };
        read_back(&doc, placed, &meant)
    }

    /// `text` without the whole definition of `id`, its own comments with it.
    ///
    /// # Errors
    /// [`EntryEditError::Config`] for a text that is not a valid file, [`EntryEditError::Absent`]
    /// when it has no entry of `id`, [`EntryEditError::NotWhole`] when that entry is a change or
    /// a hiding, [`EntryEditError::Unplaced`] for an edit that does not read back as meant.
    pub fn without_defined(text: &str, id: &HarnessId) -> Result<String, EntryEditError> {
        let before = Self::parse(text)?;
        let (at, entry) = found(&before, id).ok_or_else(|| EntryEditError::Absent(id.clone()))?;
        let kind = entry.kind();
        if kind != EntryKind::Define {
            return Err(EntryEditError::NotWhole {
                id: id.clone(),
                kind,
            });
        }
        let mut meant = before;
        meant.entries.remove(at);
        let mut doc = Doc::parse(text).map_err(|_unparsed| EntryEditError::Unplaced)?;
        let placed = doc.remove_entry(ENTRIES, at);
        read_back(&doc, placed, &meant)
    }
}

/// The entry of `id` and where it is among the entries, which are the array's items in its order.
fn found<'a>(config: &'a UserConfig, id: &HarnessId) -> Option<(usize, &'a Entry)> {
    (config.entries.iter().enumerate()).find(|(_, entry)| entry.id() == id)
}

fn fields(definition: &HarnessDefinition) -> Result<Fields, EntryEditError> {
    fields_of(definition, ORDER).map_err(|error| EntryEditError::Config(error.into()))
}

/// The edited text, when every edit was placed and it reads back as `meant`; ending in a line
/// break.
fn read_back(doc: &Doc, placed: bool, meant: &UserConfig) -> Result<String, EntryEditError> {
    let mut text = doc.text();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if placed && UserConfig::parse(&text).is_ok_and(|read| &read == meant) {
        Ok(text)
    } else {
        Err(EntryEditError::Unplaced)
    }
}

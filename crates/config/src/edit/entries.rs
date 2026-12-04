//! Edits of an array of tables (`[[harness]]`, or `harness = [{ … }]` inline) that keep the
//! person's text: a new entry goes after everything written, a changed one is edited key by key in
//! place, a removed one takes its own comments with it and leaves the comments above the next.

use toml_edit::{ArrayOfTables, Item, Table, TableLike, Value};

use super::{Doc, Fields, apply, kept_part};

/// The entries' array as the text writes it.
enum Entries<'a> {
    /// `[[name]]` tables.
    Tables(&'a mut ArrayOfTables),
    /// `name = [{ … }]`.
    Inline(&'a mut toml_edit::Array),
}

impl Doc {
    /// The array of tables `name`, whichever way the text writes it; `None` when it is absent or
    /// something else.
    fn entries(&mut self, name: &str) -> Option<Entries<'_>> {
        match self.0.as_table_mut().get_mut(name)? {
            Item::ArrayOfTables(tables) => Some(Entries::Tables(tables)),
            Item::Value(Value::Array(array)) => Some(Entries::Inline(array)),
            Item::None | Item::Value(_) | Item::Table(_) => None,
        }
    }

    /// Adds an entry saying `fields` to the array `name` (made when absent), after everything the
    /// text says. False when `name` is something other than an array of tables.
    #[must_use]
    pub(crate) fn push_entry(&mut self, name: &str, fields: &Fields) -> bool {
        let mut table = Table::new();
        apply(&mut table, None, fields);
        // What follows the last item (comments at the end, or a file of comments alone) stays
        // above the new entry, where the person wrote it; a blank line parts it from what is
        // written before.
        let trailing = self.0.trailing().as_str().unwrap_or_default().to_owned();
        let written = !self.0.as_table().is_empty();
        let prefix = if written && !trailing.starts_with('\n') {
            format!("\n{trailing}")
        } else {
            trailing
        };
        if self.0.as_table().contains_key(name) {
            match self.entries(name) {
                Some(Entries::Tables(tables)) => {
                    table.decor_mut().set_prefix(prefix);
                    tables.push(table);
                }
                Some(Entries::Inline(array)) => {
                    array.push(Value::InlineTable(table.into_inline_table()));
                    return true;
                }
                None => return false,
            }
        } else {
            table.decor_mut().set_prefix(prefix);
            let mut tables = ArrayOfTables::new();
            tables.push(table);
            self.0
                .as_table_mut()
                .insert(name, Item::ArrayOfTables(tables));
        }
        self.0.set_trailing("");
        true
    }

    /// Makes the entry at `at` of the array `name` say `after` where it said `before`, key by key.
    /// False when there is no such entry.
    #[must_use]
    pub(crate) fn edit_entry(
        &mut self,
        name: &str,
        at: usize,
        before: &Fields,
        after: &Fields,
    ) -> bool {
        let table: Option<&mut dyn TableLike> = match self.entries(name) {
            Some(Entries::Tables(tables)) => tables.get_mut(at).map(|t| t as &mut dyn TableLike),
            Some(Entries::Inline(array)) => match array.get_mut(at) {
                Some(Value::InlineTable(table)) => Some(table as &mut dyn TableLike),
                Some(_) | None => None,
            },
            None => None,
        };
        let Some(table) = table else {
            return false;
        };
        apply(table, Some(before), after);
        true
    }

    /// Removes the entry at `at` of the array `name`, and the array once it is empty. False when
    /// there is no such entry.
    #[must_use]
    pub(crate) fn remove_entry(&mut self, name: &str, at: usize) -> bool {
        // The comments above the removed entry that are not its own, for the end of the file
        // when no entry follows it.
        let mut to_end = None;
        let empty = match self.entries(name) {
            Some(Entries::Tables(tables)) if at < tables.len() => {
                let removed = tables.remove(at);
                let prefix = removed.decor().prefix().and_then(|raw| raw.as_str());
                let kept = prefix.map_or("", kept_part).to_owned();
                match tables.get_mut(at) {
                    Some(next) if !kept.is_empty() => {
                        let rest = next.decor().prefix().and_then(|raw| raw.as_str());
                        let joined = joined(&kept, rest.unwrap_or_default());
                        next.decor_mut().set_prefix(joined);
                    }
                    Some(_) => {}
                    None => to_end = Some(kept).filter(|kept| !kept.is_empty()),
                }
                tables.is_empty()
            }
            Some(Entries::Inline(array)) if at < array.len() => {
                array.remove(at);
                array.is_empty()
            }
            Some(Entries::Tables(_) | Entries::Inline(_)) | None => return false,
        };
        if empty {
            self.0.as_table_mut().remove(name);
        }
        if let Some(kept) = to_end {
            let rest = self.0.trailing().as_str().unwrap_or_default().to_owned();
            self.0.set_trailing(joined(&kept, &rest));
        }
        true
    }
}

/// `kept` above `rest`, with one blank line between them where `kept` ends in one.
fn joined(kept: &str, rest: &str) -> String {
    let rest = if kept.ends_with("\n\n") {
        rest.strip_prefix('\n').unwrap_or(rest)
    } else {
        rest
    };
    format!("{kept}{rest}")
}

/// An inline table saying `fields`, for an array written inline.
#[cfg(test)]
fn inline(fields: &Fields) -> toml_edit::InlineTable {
    let mut table = Table::new();
    apply(&mut table, None, fields);
    table.into_inline_table()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> Fields {
        vec![
            ("id", Some(toml::Value::String("b".to_owned()))),
            (
                "argv",
                Some(toml::Value::Array(vec![toml::Value::String(
                    "b".to_owned(),
                )])),
            ),
            ("env", None),
        ]
    }

    #[test]
    fn an_entry_is_written_with_the_keys_set_in_order() {
        assert_eq!(
            inline(&fields()).to_string(),
            "{ id = \"b\", argv = [\"b\"] }"
        );
        let mut doc = Doc::parse("[[e]]\nid = \"a\"\n").unwrap();
        assert!(doc.push_entry("e", &fields()));
        assert_eq!(
            doc.text(),
            "[[e]]\nid = \"a\"\n\n[[e]]\nid = \"b\"\nargv = [\"b\"]\n"
        );
    }

    #[test]
    fn a_key_that_is_not_an_array_of_tables_is_not_edited() {
        let mut doc = Doc::parse("e = 1\n").unwrap();
        assert!(!doc.push_entry("e", &fields()));
        assert!(!doc.remove_entry("e", 0));
        assert!(!doc.edit_entry("e", 0, &fields(), &fields()));
    }
}

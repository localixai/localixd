//! Edits of a TOML file's text that keep what the person wrote: their comments, order, spacing and
//! layout, wherever a table is (a `[header]`, dotted keys, an inline table). A changed key keeps
//! its place and the comment after it; a new key goes after the table's last; a new table after its
//! kin; a removed table takes its own comments with it and leaves the comments above the next one.
//! Built on `toml_edit`, the same spec-1.1 parser `toml` reads with (AGENTS.md R2: why it won over
//! edits line by line).
//!
//! What a table says is given as its fields, one per key in the file's order, so the edit and
//! the file written afresh come from one description of each table.

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

mod entries;

/// A value as `toml` reads and writes it, turned into one `toml_edit` writes in place.
fn value_of(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(text) => Value::from(text.as_str()),
        toml::Value::Integer(number) => Value::from(*number),
        toml::Value::Float(number) => Value::from(*number),
        toml::Value::Boolean(flag) => Value::from(*flag),
        toml::Value::Datetime(moment) => Value::from(moment.to_string().as_str()),
        toml::Value::Array(items) => Value::Array(items.iter().map(value_of).collect::<Array>()),
        toml::Value::Table(table) => Value::InlineTable(
            table
                .iter()
                .map(|(key, value)| (key.as_str(), value_of(value)))
                .collect::<InlineTable>(),
        ),
    }
}

/// What `value` says as a table's fields, in `order`: each key with its value, `None` where unset.
///
/// # Errors
/// When `value` is not a table to TOML (a bug of the caller's type).
pub(crate) fn fields_of<T: serde::Serialize>(
    value: &T,
    order: &[&'static str],
) -> Result<Fields, toml::ser::Error> {
    let table = toml::Table::try_from(value)?;
    Ok(order
        .iter()
        .map(|key| (*key, table.get(*key).cloned()))
        .collect())
}

/// A table's keys in the order they are written, each with its value or `None` when unset.
pub(crate) type Fields = Vec<(&'static str, Option<toml::Value>)>;

/// A text edited to say what was meant: the person's text kept where every edit was placed,
/// written afresh where one was not (`rewritten`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited<T> {
    /// The file's new text.
    pub text: String,
    /// What it says.
    pub config: T,
    /// Whether the text was written afresh, the person's comments and layout lost.
    pub rewritten: bool,
}

/// A text parsed for editing.
pub(crate) struct Doc(DocumentMut);

impl Doc {
    /// `text` for editing.
    ///
    /// # Errors
    /// When it is not TOML.
    pub(crate) fn parse(text: &str) -> Result<Self, toml_edit::TomlError> {
        text.parse().map(Self)
    }

    /// The text as edited.
    pub(crate) fn text(&self) -> String {
        self.0.to_string()
    }

    /// The table at `path`, made (an implicit parent, so it writes no header of its own) when it
    /// is missing; `None` when something other than a table sits on the way.
    fn table_mut(&mut self, path: &[&str]) -> Option<&mut Item> {
        // A file of comments alone keeps them in its trailing text, which is written after every
        // table: they go above the first table made instead, where the person wrote them.
        let leading = if self.0.as_table().is_empty() {
            let trailing = self.0.trailing().as_str().unwrap_or_default().to_owned();
            self.0.set_trailing("");
            trailing
        } else {
            String::new()
        };
        let mut item = self.0.as_item_mut();
        for (depth, key) in path.iter().enumerate() {
            let inline = item.is_inline_table();
            let table = item.as_table_like_mut()?;
            if !table.contains_key(key) {
                let made = if inline {
                    Item::Value(Value::InlineTable(InlineTable::new()))
                } else {
                    let mut made = Table::new();
                    made.set_implicit(depth + 1 < path.len());
                    Item::Table(made)
                };
                table.insert(key, made);
            }
            item = table.get_mut(key)?;
        }
        if let Some(table) = item.as_table_mut().filter(|_| !leading.is_empty()) {
            table.decor_mut().set_prefix(leading);
        }
        item.is_table_like().then_some(item)
    }

    /// Makes the table at `path` say `after` where it said `before`: only the keys whose value
    /// changed are touched. A table that is missing is added; `after` as `None` removes it.
    /// Returns false when the edit could not be placed.
    #[must_use]
    pub(crate) fn edit_table(
        &mut self,
        path: &[&str],
        before: Option<&Fields>,
        after: Option<&Fields>,
    ) -> bool {
        let Some(after) = after else {
            return before.is_none() || self.remove(path);
        };
        let Some(table) = self.table_mut(path).and_then(Item::as_table_like_mut) else {
            return false;
        };
        apply(table, before, after);
        true
    }

    /// Removes the table at `path` with its keys; true when it is gone.
    fn remove(&mut self, path: &[&str]) -> bool {
        let Some((last, parents)) = path.split_last() else {
            return false;
        };
        let mut item = self.0.as_item_mut();
        for key in parents {
            let Some(next) = item
                .as_table_like_mut()
                .and_then(|table| table.get_mut(key))
            else {
                return true;
            };
            item = next;
        }
        let Some(table) = item.as_table_like_mut() else {
            return false;
        };
        if let Some(Item::Table(removed)) = table.remove(last) {
            let prefix = removed.decor().prefix().and_then(|raw| raw.as_str());
            let kept = prefix.map_or("", kept_part).to_owned();
            if !kept.is_empty() {
                self.lead_into_next(removed.position(), &kept);
            }
        }
        true
    }

    /// Puts `kept` above the first table written after `position`, or at the end of the file
    /// when none is.
    fn lead_into_next(&mut self, position: Option<isize>, kept: &str) {
        let mut tables = Vec::new();
        positions(self.0.as_table(), &mut Vec::new(), &mut tables);
        let next = tables
            .into_iter()
            .filter(|(at, _)| position.is_none_or(|removed| *at > removed))
            .min_by_key(|(at, _)| *at);
        let mut item = self.0.as_item_mut();
        for key in next.iter().flat_map(|(_, path)| path) {
            match item.as_table_mut().and_then(|table| table.get_mut(key)) {
                Some(inner) => item = inner,
                None => return,
            }
        }
        let join = |rest: &str| {
            let rest = if kept.ends_with("\n\n") {
                rest.strip_prefix('\n').unwrap_or(rest)
            } else {
                rest
            };
            format!("{kept}{rest}")
        };
        if let (Some(_), Some(table)) = (next, item.as_table_mut()) {
            let rest = table
                .decor()
                .prefix()
                .and_then(|raw| raw.as_str())
                .unwrap_or_default();
            let joined = join(rest);
            table.decor_mut().set_prefix(joined);
        } else {
            let rest = self.0.trailing().as_str().unwrap_or_default().to_owned();
            self.0.set_trailing(join(&rest));
        }
    }
}

/// What of a removed table's leading text is not its own: every line up to its last blank one,
/// when a comment is among them. The comment lines right above a header are the table's.
fn kept_part(prefix: &str) -> &str {
    let mut end = 0;
    let mut at = 0;
    for line in prefix.split_inclusive('\n') {
        at += line.len();
        if line.ends_with('\n') && line.trim().is_empty() {
            end = at;
        }
    }
    let kept = prefix.get(..end).unwrap_or_default();
    if kept.trim().is_empty() { "" } else { kept }
}

/// Every explicit table under `table` with its position in the file and its path.
fn positions(table: &Table, path: &mut Vec<String>, found: &mut Vec<(isize, Vec<String>)>) {
    for (key, item) in table {
        if let Item::Table(inner) = item {
            path.push(key.to_owned());
            if let (Some(at), false) = (inner.position(), inner.is_implicit()) {
                found.push((at, path.clone()));
            }
            positions(inner, path, found);
            path.pop();
        }
    }
}

/// Makes `table` say `after` where it said `before`: only the keys whose value changed are
/// touched, each keeping its place and comment.
fn apply(table: &mut dyn toml_edit::TableLike, before: Option<&Fields>, after: &Fields) {
    for (key, now) in after {
        let was = before.and_then(|fields| {
            fields
                .iter()
                .find_map(|(name, value)| (name == key).then_some(value.as_ref()))
                .flatten()
        });
        if was == now.as_ref() {
            continue;
        }
        match now {
            None => {
                table.remove(key);
            }
            Some(value) => set(table, key, value_of(value)),
        }
    }
}

/// Sets `key` to `value`: in place with the old value's spacing and trailing comment when it is
/// set, after the table's last key when it is not.
fn set(table: &mut dyn toml_edit::TableLike, key: &str, mut value: Value) {
    if let Some(Item::Value(old)) = table.get_mut(key) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
        return;
    }
    table.insert(key, Item::Value(value));
}

/// A file written afresh, each table as its header and its keys, for when an edit cannot keep
/// the person's text.
pub(crate) fn fresh(tables: &[(Vec<String>, Fields)]) -> String {
    let mut edits = Doc(DocumentMut::new());
    for (path, fields) in tables {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        // A fresh document has nothing on the way to a table, so every edit is placed.
        let _placed = edits.edit_table(&path, None, Some(fields));
    }
    edits.text()
}

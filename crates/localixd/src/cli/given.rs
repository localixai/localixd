//! What a command line gave the command that runs, read by [`super::spec`]'s builders into
//! [`super::Command`]: its arguments, and each option given with its value.

use crate::devices_command::{Changes, Expiry};

/// What a command line gave the command that runs: its arguments and its options' values.
#[derive(Debug, Default)]
pub(crate) struct Given {
    /// The arguments, in order.
    pub(crate) args: Vec<String>,
    /// Each option given, by its `--long`, with its value (the last one given counts).
    pub(crate) values: Vec<(&'static str, Option<String>)>,
}

impl Given {
    /// Sets an option; a later one replaces an earlier one.
    pub(crate) fn set(&mut self, long: &'static str, value: Option<String>) {
        self.values.retain(|(each, _)| *each != long);
        self.values.push((long, value));
    }

    pub(crate) fn flag(&self, long: &str) -> bool {
        self.values.iter().any(|(each, _)| *each == long)
    }

    pub(crate) fn value(&self, long: &str) -> Option<String> {
        self.values
            .iter()
            .find(|(each, _)| *each == long)
            .and_then(|(_, value)| value.clone())
    }

    pub(crate) fn arg(&self, index: usize) -> Option<String> {
        self.args.get(index).cloned()
    }

    /// A required argument; the parser gave it, so none is only a parser's mistake, read empty.
    pub(crate) fn must(&self, index: usize) -> String {
        self.arg(index).unwrap_or_default()
    }

    /// A comma separated list: each item trimmed, empty ones dropped.
    pub(crate) fn list(&self, long: &str) -> Option<Vec<String>> {
        self.value(long).map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        })
    }

    pub(crate) fn changes(&self) -> Changes {
        Changes {
            name: self.value("--name"),
            profile: self.value("--profile"),
            folders: self.list("--folders"),
            harnesses: self.list("--harnesses"),
            expires: self.value("--expires").map(|day| {
                if day == "never" {
                    Expiry::Never
                } else {
                    Expiry::On(day)
                }
            }),
        }
    }
}

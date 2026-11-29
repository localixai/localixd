//! `localixd harness available`: every agent the registry lists, how each would be installed on
//! this machine, and which are added.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use localixd_registry::definition::definition_for;
use localixd_registry::{Entry, Platform};

use super::{AddError, agents, entries, read_installed};
use crate::registry::{Source, this_platform};

/// `text` padded with spaces to `width` characters, as `padEnd` counts them.
fn pad_end(text: &str, width: usize) -> String {
    let short = width.saturating_sub(text.encode_utf16().count());
    format!("{text}{}", " ".repeat(short))
}

fn how_here(entry: &Entry, platform: Option<Platform>, agents: &str) -> String {
    match definition_for(entry, platform, agents) {
        Ok(plan) => plan.kind().to_owned(),
        Err(error) => format!("not here: {error}"),
    }
}

/// Every agent the registry lists, and how each would be installed on this machine.
///
/// # Errors
/// [`AddError`] when the registry or the installed file cannot be read.
pub async fn available(home: &Path, env: &BTreeMap<String, String>) -> Result<String, AddError> {
    let installed: BTreeSet<String> = read_installed(home)?
        .definitions()
        .iter()
        .map(|definition| definition.id.to_string())
        .collect();
    let (platform, root) = (this_platform(), agents(home).to_string_lossy().into_owned());
    let mut text = String::new();
    for entry in entries(&Source::from_env(env), home).await? {
        let mark = if installed.contains(&entry.id) {
            " (added)"
        } else {
            ""
        };
        let how = how_here(&entry, platform, &root);
        let (id, name) = (pad_end(&entry.id, 24), pad_end(&entry.name, 24));
        let version = pad_end(entry.version.as_str(), 12);
        let _ = writeln!(text, "{id} {name} {version} {how}{mark}");
    }
    Ok(text)
}

//! `localixd harness available`: every agent the registry lists, how each would be installed on
//! this machine, and which are added.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use localixd_registry::definition::definition_for;
use localixd_registry::{Entry, Platform};

use localixd_contracts::ext::manage::RegistryAgent;
use localixd_contracts::ids::HarnessId;

use super::{AddError, agents as agents_folder, entries, read_installed};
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
    let (platform, root) = (this_platform(), agents_root(home));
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

/// Every agent the registry lists, as a client reads it (`_ai.localix/harnesses/available`): how
/// each would be installed here or why it cannot be, whether it is added, and its icon when the
/// daemon keeps one (an added agent's, or one the registry's cache holds).
///
/// # Errors
/// [`AddError`] when the registry or the installed file cannot be read.
pub async fn registry_agents(
    home: &Path,
    env: &BTreeMap<String, String>,
) -> Result<Vec<RegistryAgent>, AddError> {
    let installed: BTreeMap<String, Option<String>> = read_installed(home)?
        .definitions()
        .iter()
        .map(|definition| {
            let icon = definition
                .icon
                .as_ref()
                .map(|icon| icon.as_str().to_owned());
            (definition.id.to_string(), icon)
        })
        .collect();
    let cached = crate::registry::read_cache(home).map_or_else(BTreeMap::new, |cache| cache.icons);
    let (platform, root) = (this_platform(), agents_root(home));
    let mut found = Vec::new();
    for entry in entries(&Source::from_env(env), home).await? {
        let Ok(id) = HarnessId::try_from(entry.id.clone()) else {
            continue;
        };
        let (install, unavailable) = match definition_for(&entry, platform, &root) {
            Ok(plan) => (Some(plan.kind().to_owned()), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let own = installed.get(&entry.id);
        let icon = own
            .cloned()
            .flatten()
            .or_else(|| cached.get(&entry.id).map(|icon| icon.svg.clone()));
        found.push(RegistryAgent {
            id,
            name: entry.name.clone(),
            version: entry.version.as_str().to_owned(),
            description: (!entry.description.is_empty()).then(|| entry.description.clone()),
            icon,
            install,
            unavailable,
            added: own.is_some(),
        });
    }
    Ok(found)
}

fn agents_root(home: &Path) -> String {
    agents_folder(home).to_string_lossy().into_owned()
}

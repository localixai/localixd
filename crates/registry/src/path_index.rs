//! The names on PATH, first folder first, as a shell meets them.

use std::collections::BTreeMap;

use crate::look::{Look, Pending};
use crate::path::{is_absolute, normalize};

/// One name on PATH: where it was found, and whether it is a link or a plain file there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathCommand {
    /// Its name.
    pub(crate) name: String,
    /// The PATH folder it is in, as PATH writes it (trailing slashes dropped).
    pub(crate) dir: String,
    /// Its path.
    pub(crate) path: String,
    /// A symbolic link there.
    pub(crate) link: bool,
    /// A regular file there.
    pub(crate) file: bool,
}

/// The folders of PATH, each once and in order. A relative one is left out: what it names
/// depends on where the daemon happens to stand, so nothing found there is a harness.
pub(crate) fn path_folders(path: Option<&str>, separator: char) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    for dir in path.unwrap_or_default().split(separator) {
        if !is_absolute(dir) {
            continue;
        }
        let trimmed = dir.trim_end_matches('/');
        let folder = if trimmed.is_empty() { "/" } else { trimmed };
        if !folders.iter().any(|known| known == folder) {
            folders.push(folder.to_owned());
        }
    }
    folders
}

/// Every name on PATH, first folder first. Dot files are not commands. Every folder is asked at
/// once: one not answered yet holds back the index, never the reads of the others.
pub(crate) fn path_commands(
    path: Option<&str>,
    separator: char,
    look: &mut Look<'_>,
) -> Result<Vec<PathCommand>, Pending> {
    let mut commands = Vec::new();
    let mut pending = false;
    for dir in path_folders(path, separator) {
        let Ok(entries) = look.list(&dir) else {
            pending = true;
            continue;
        };
        for entry in entries {
            if entry.name.starts_with('.') || !(entry.link || entry.file) {
                continue;
            }
            commands.push(PathCommand {
                path: normalize(&format!("{dir}/{}", entry.name)),
                name: entry.name.clone(),
                dir: dir.clone(),
                link: entry.link,
                file: entry.file,
            });
        }
    }
    if pending { Err(Pending) } else { Ok(commands) }
}

/// The commands by name, each name's in PATH order.
pub(crate) fn by_name(commands: &[PathCommand]) -> BTreeMap<&str, Vec<&PathCommand>> {
    let mut names: BTreeMap<&str, Vec<&PathCommand>> = BTreeMap::new();
    for command in commands {
        names
            .entry(command.name.as_str())
            .or_default()
            .push(command);
    }
    names
}

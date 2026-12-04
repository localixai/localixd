//! Whether a command on PATH is the program a registry build would unpack, decided without running
//! it. Its name must be the build's command; a name shorter than four characters is never enough. A
//! compound name (with a dash, dot, underscore or digit) is its maker's. A name that is one plain
//! word could be any program's, so it needs a folder on its way named for more than that word: the
//! maker's own (`.word`, `word-ai`, `org-word-cli`), as an installer or a package manager leaves
//! it. A folder named by the bare word is not enough: a package manager names another program's
//! folder so too.

use std::collections::BTreeMap;

use localixd_harness::text::js_length;

use crate::look::{Look, Pending};
use crate::path::{basename, dirname, inside};
use crate::path_index::PathCommand;

const SHORTEST_NAME: usize = 4;

/// `^[a-z]+$`, case aside.
fn plain_word(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphabetic())
}

/// Whether a folder on the way names `word` with something more beside it: a segment that is
/// not the bare word, but has it among its runs of letters and digits.
pub(crate) fn makers_folder(word: &str, folders: &[&str]) -> bool {
    let lower = word.to_lowercase();
    folders.iter().any(|folder| {
        folder.split('/').any(|segment| {
            let name = segment.to_lowercase();
            name != lower
                && name
                    .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
                    .any(|run| run == lower)
        })
    })
}

/// The first command on PATH that is the build whose command is `cmd`: an executable file of
/// that name, outside the daemon's home, its name enough or its folders the maker's. A `vouched`
/// entry (the daemon's own list, [`crate::extra`]) is its name alone: its makers are known, so a
/// short or plain name in any folder is theirs. The commands of the name are asked in order: an
/// earlier one not answered yet holds back the answer, as the first match must win.
pub(crate) fn binary_command<'c>(
    cmd: &str,
    vouched: bool,
    names: &BTreeMap<&str, Vec<&'c PathCommand>>,
    excluded: &[String],
    look: &mut Look<'_>,
) -> Result<Option<&'c PathCommand>, Pending> {
    let name = basename(cmd);
    if !vouched && js_length(name) < SHORTEST_NAME {
        return Ok(None);
    }
    for command in names.get(name).into_iter().flatten() {
        let stat = look.stat(&command.path)?;
        if !stat.is_some_and(|stat| stat.file && stat.executable) {
            continue;
        }
        let real = look.real(&command.path)?.unwrap_or(&command.path);
        if excluded
            .iter()
            .any(|folder| inside(real, folder) || inside(&command.path, folder))
        {
            continue;
        }
        if !vouched && plain_word(name) && !makers_folder(name, &[&command.dir, dirname(real)]) {
            continue;
        }
        return Ok(Some(command));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::makers_folder;

    #[test]
    fn a_makers_folder_names_the_word_with_more_beside_it() {
        assert!(makers_folder("agent", &["/home/me/.agent/bin"]));
        assert!(makers_folder(
            "agent",
            &["/opt/homebrew/Cellar/acme-agent-cli/1.0/bin"]
        ));
        assert!(!makers_folder(
            "agent",
            &["/opt/homebrew/Cellar/agent/1.0/bin"]
        ));
        assert!(!makers_folder("agent", &["/usr/local/bin"]));
    }
}

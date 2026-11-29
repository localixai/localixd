//! A root's repository from the files alone, the deciding half: where a worktree's `.git` file
//! says its git folder is, and which changes in
//! a git folder move the repository (a stage, a commit, a checkout) rather than only add objects.
//! Reading `.git` is `localixd-fs`'s (`git_dir::dot_git`); walking up from a root is the shell's.

use std::path::{Component, Path, PathBuf};

/// The folders of a git folder whose changes alone do not move the repository: new objects, the
/// index's cache of trees, the reflogs.
const QUIET: &[&str] = &["objects", "subtree-cache", "logs"];

/// The git folder a `.git` file in `folder` names (`gitdir: <path>`, on a line of its own; a
/// relative path is from `folder`), as `/^gitdir:\s*(.+)$/m` reads it; `None` when no line says.
#[must_use]
pub fn named_by(folder: &Path, text: &str) -> Option<PathBuf> {
    let at = text
        .match_indices("gitdir:")
        .map(|(at, _)| at)
        .find(|&at| at == 0 || text.get(..at).is_some_and(|before| before.ends_with('\n')))?;
    let rest = text.get(at.saturating_add("gitdir:".len())..)?;
    // `\s*` may run over line ends; `(.+)$` is the rest of the line it lands on.
    let rest = rest.trim_start();
    let line = rest.split(['\n', '\r']).next().unwrap_or_default().trim();
    if line.is_empty() {
        return None;
    }
    let named = Path::new(line);
    Some(if named.is_absolute() {
        lexical(named)
    } else {
        lexical(&folder.join(named))
    })
}

/// `path` with `.` and `..` taken out by its segments, as Node's `resolve` does (no link read).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::with_capacity(path.as_os_str().len());
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => out.push(part),
        }
    }
    out
}

/// Whether a change of a git folder's `dirs` (relative to it; `None`: too much to say) is the
/// repository's own state, not only new objects, the tree cache or the logs.
#[must_use]
pub fn moves_repository(dirs: Option<&[String]>) -> bool {
    dirs.is_none_or(|dirs| {
        dirs.iter().any(|dir| {
            let top = dir.split('/').next().unwrap_or_default();
            !QUIET.contains(&top)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_file_names_its_git_folder_by_a_relative_or_absolute_path() {
        let tree = Path::new("/repo/tree");
        let named = named_by(tree, "gitdir: ../.git/worktrees/tree\n");
        assert_eq!(named, Some(PathBuf::from("/repo/.git/worktrees/tree")));
        let named = named_by(tree, "x\ngitdir:   /elsewhere/.git/modules/m  \r\n");
        assert_eq!(named, Some(PathBuf::from("/elsewhere/.git/modules/m")));
        assert_eq!(named_by(tree, "  gitdir: /no\n"), None);
        assert_eq!(named_by(tree, "gitdir:\n"), None);
    }

    #[test]
    fn objects_logs_and_the_tree_cache_alone_do_not_move_the_repository() {
        let dirs = |dirs: &[&str]| dirs.iter().map(|&dir| dir.to_owned()).collect::<Vec<_>>();
        assert!(!moves_repository(Some(&dirs(&[
            "objects/ab",
            "logs",
            "subtree-cache"
        ]))));
        assert!(moves_repository(Some(&dirs(&["objects/ab", ""]))));
        assert!(moves_repository(Some(&dirs(&["refs/heads"]))));
        assert!(moves_repository(Some(&dirs(&["objectsx"]))));
        assert!(moves_repository(None));
        assert!(!moves_repository(Some(&[])));
    }
}

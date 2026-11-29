//! What a folder's `.git` is, read from the files alone with no git started: a repository's own
//! folder, a worktree's file that names its git folder (`gitdir: <path>`, which
//! `localixd-files`'s `git_dir` reads), or nothing.
//! Blocking: run it under [`crate::bounded`]; a read given up on is taken as nothing there.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// How much of a `.git` file is read: its one `gitdir:` line, with room to spare.
const DOT_GIT_BYTES: u64 = 64 * 1024;

/// What a folder's `.git` is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DotGit {
    /// A folder (links followed, as `stat` follows them): the repository's own, at this path.
    Folder(PathBuf),
    /// A file, with its text (a worktree's, or a submodule's).
    File(String),
    /// Nothing there, or nothing that reads.
    Absent,
}

/// What `folder/.git` is.
#[must_use]
pub fn dot_git(folder: &Path) -> DotGit {
    let path = folder.join(".git");
    match fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => DotGit::Folder(path),
        Ok(meta) if meta.is_file() => {
            let mut text = String::new();
            let read = File::open(&path)
                .and_then(|file| file.take(DOT_GIT_BYTES).read_to_string(&mut text));
            if read.is_ok() {
                DotGit::File(text)
            } else {
                DotGit::Absent
            }
        }
        Ok(_) | Err(_) => DotGit::Absent,
    }
}

//! `localixd-fs`'s tests: the cases that need the machine (a real tree with real links, a real
//! watch, git's real output, a session file being written), with `localixd-files`'s machines
//! composed as the shell composes them ([`shell::Shell`]).
//!
//! The watch tests drive the machine's own watch (`FSEvents`, inotify), which starts listening a
//! moment after it is opened and lags under a machine's full test load: they write a marker
//! until the watch has said it (a write before the system's stream started is never said), and
//! give each wait seconds, not milliseconds.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed assertion is the test's failure"
)]

mod bounded;
mod guard;
mod hub;
mod list;
mod looks;
mod print;
mod read;
mod search;
mod sessions;
mod shell;
mod watch;

use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// A fresh folder under the system's temporary one, by its real path (`/private/var/...` on
/// macOS, as the daemon's roots always are), removed when dropped (test-fixture-raii).
pub(crate) struct Folder {
    _dir: TempDir,
    pub(crate) path: PathBuf,
}

impl Folder {
    pub(crate) fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let path = std::fs::canonicalize(dir.path()).unwrap();
        Self { _dir: dir, path }
    }

    pub(crate) fn at(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    /// Writes `relative` (its folders made), with `text`.
    pub(crate) fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.at(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    pub(crate) fn link(&self, relative: &str, to: &Path) {
        std::os::unix::fs::symlink(to, self.at(relative)).unwrap();
    }
}

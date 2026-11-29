//! A log file that stays bounded: lines appended to a
//! file only its owner reads (0600), and once the next line would take it past its size, the file
//! moved aside to `<file>.1` (one kept, the one before replaced) and a new one begun. The daemon's
//! own log and `access.log` are such files.
//!
//! Nothing is held between lines: each append opens the file, reads its size from the file
//! itself and writes the line in one `write` with `O_APPEND`, so lines of several tasks, or of a
//! `serve` and an `acp --embedded` on one folder, never interleave within a line and the size is
//! never a stale count. The move aside is checked against the file this append opened: a file
//! another writer has just begun is never moved over the one it moved aside.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

/// Past this a log file is moved aside: 5 MB.
pub const LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// One bounded log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appender {
    path: PathBuf,
    aside: PathBuf,
    max: u64,
}

impl Appender {
    /// The file at `path`, moved aside past `max` bytes.
    #[must_use]
    pub fn new(path: PathBuf, max: u64) -> Self {
        let mut aside = path.clone().into_os_string();
        aside.push(".1");
        Self {
            path,
            aside: PathBuf::from(aside),
            max,
        }
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where it is moved aside: `<file>.1`.
    #[must_use]
    pub fn aside(&self) -> &Path {
        &self.aside
    }

    fn open(&self) -> std::io::Result<File> {
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)
    }

    /// Appends `line` (its newline included). A file that already holds something and would grow
    /// past the bound with it is moved aside first, and the line begins a new one.
    ///
    /// # Errors
    /// What the system said when the file cannot be opened, moved or written (a full disk, a
    /// folder gone); the caller decides whether that stops anything (a log never does).
    pub fn append(&self, line: &[u8]) -> std::io::Result<()> {
        let mut file = self.open()?;
        let held = file.metadata()?;
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if held.len() > 0 && held.len().saturating_add(len) > self.max {
            // Moved aside only while the path is still the file opened here: another writer may
            // have moved it and begun a new one since.
            let same = std::fs::metadata(&self.path)
                .is_ok_and(|now| now.ino() == held.ino() && now.dev() == held.dev());
            if same {
                std::fs::rename(&self.path, &self.aside)?;
            }
            file = self.open()?;
        }
        file.write_all(line)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use proptest::prelude::*;

    use super::*;

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn a_line_past_the_bound_moves_the_file_aside_once() {
        let dir = tempfile::tempdir().unwrap();
        let log = Appender::new(dir.path().join("access.log"), 10);
        log.append(b"aaaa\n").unwrap();
        log.append(b"bbbb\n").unwrap();
        log.append(b"cccc\n").unwrap();
        log.append(b"dddd\n").unwrap();
        log.append(b"eeee\n").unwrap();
        assert_eq!(read(log.path()), "eeee\n");
        assert_eq!(read(log.aside()), "cccc\ndddd\n");
        let mode = std::fs::metadata(log.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_line_longer_than_the_bound_is_written_whole_to_an_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let log = Appender::new(dir.path().join("daemon.log"), 4);
        log.append(b"a long line\n").unwrap();
        assert_eq!(read(log.path()), "a long line\n");
        assert!(!log.aside().exists());
    }

    proptest! {
        /// Against a model: every line kept is in the two files, in order, the newest ones last;
        /// the file never holds more than the bound but for a single line longer than it; what
        /// was moved aside is exactly the lines before.
        #[test]
        fn the_two_files_are_the_last_lines_in_order(
            lines in proptest::collection::vec(1_usize..12, 0..60),
            max in 1_u64..40,
        ) {
            let dir = tempfile::tempdir().unwrap();
            let log = Appender::new(dir.path().join("log"), max);
            let (mut file, mut aside) = (String::new(), String::new());
            for (n, len) in lines.iter().enumerate() {
                let line = format!("{}\n", char::from(b'a' + u8::try_from(n % 26).unwrap())
                    .to_string()
                    .repeat(*len));
                let size = u64::try_from(file.len()).unwrap();
                if size > 0 && size + u64::try_from(line.len()).unwrap() > max {
                    aside = std::mem::take(&mut file);
                }
                file.push_str(&line);
                log.append(line.as_bytes()).unwrap();
            }
            prop_assert_eq!(read(log.path()), file);
            prop_assert_eq!(read(log.aside()), aside);
        }
    }
}

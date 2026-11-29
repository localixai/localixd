//! One look into a folder the watch cannot have seen filled (`looks` says which and when): what
//! it holds is named once, as if each entry had just changed. Bounded: past [`MOST_SCANNED`]
//! entries, or when the folder cannot be read, it says "read again" instead (S6).

use std::path::{Path, PathBuf};

/// More entries than this in one look is said as "read again" (`None`), the rest not named: a
/// big tree moved in is a reason to read the root again, not to name every file.
pub(super) const MOST_SCANNED: usize = 1024;

/// Whether a folder made under the watch is looked into: inotify, on Linux, adds its watch only
/// after reading that it was made. `FSEvents` watches the whole tree by path and needs no look.
pub(super) const LOOKS_INTO_NEW_FOLDERS: bool = cfg!(target_os = "linux");

/// Names each entry of `folder` that is not a folder (a link is named, never followed: S2), and
/// with `deep` each of its folders' too, under the folder's name as the watch reported it,
/// through `report`, until it returns false. Past [`MOST_SCANNED`] entries, or when a folder
/// cannot be read, says `None` once: what it holds cannot be named. A folder gone already says
/// nothing: its removal is an event of its own.
pub(super) fn scan(folder: &Path, deep: bool, mut report: impl FnMut(Option<PathBuf>) -> bool) {
    if !name_entries(folder, deep, &mut report) {
        report(None);
    }
}

/// Reports what the folders hold; false when it could not all be named (too many entries, or one
/// unreadable), true also when `report` stopped listening.
fn name_entries(
    folder: &Path,
    deep: bool,
    report: &mut impl FnMut(Option<PathBuf>) -> bool,
) -> bool {
    let mut folders = vec![folder.to_path_buf()];
    let mut seen = 0_usize;
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        };
        for entry in entries {
            seen = seen.saturating_add(1);
            if seen > MOST_SCANNED {
                return false;
            }
            // `DirEntry::file_type` does not follow a link, so a link to a folder is named too.
            let Ok((kind, name)) =
                entry.and_then(|entry| Ok((entry.file_type()?, entry.file_name())))
            else {
                return false;
            };
            let path = folder.join(name);
            if kind.is_dir() {
                if deep {
                    folders.push(path);
                }
            } else if !report(Some(path)) {
                return true;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scanned(folder: &Path, deep: bool) -> Vec<Option<PathBuf>> {
        let mut said = Vec::new();
        scan(folder, deep, |path| {
            said.push(path);
            true
        });
        said.sort();
        said
    }

    #[test]
    fn a_new_folder_names_its_files_and_links_not_its_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.jsonl"), "one\n").unwrap();
        std::os::unix::fs::symlink(dir.path().join("sub"), dir.path().join("link")).unwrap();
        let expected = vec![
            Some(dir.path().join("a.jsonl")),
            Some(dir.path().join("link")),
        ];
        assert_eq!(scanned(dir.path(), false), expected);
    }

    #[test]
    fn a_deep_look_names_what_every_folder_under_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("top"), "").unwrap();
        std::fs::write(dir.path().join("a/b/low"), "").unwrap();
        let expected = vec![
            Some(dir.path().join("a/b/low")),
            Some(dir.path().join("top")),
        ];
        assert_eq!(scanned(dir.path(), true), expected);
    }

    #[test]
    fn more_entries_than_the_most_is_said_as_read_again() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..=MOST_SCANNED {
            std::fs::write(dir.path().join(format!("f{n}")), "").unwrap();
        }
        let said = scanned(dir.path(), false);
        assert_eq!(said.len(), MOST_SCANNED + 1);
        assert_eq!(said.iter().filter(|path| path.is_none()).count(), 1);
    }

    #[test]
    fn a_folder_gone_already_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(scanned(&dir.path().join("gone"), false), Vec::new());
    }

    #[test]
    fn a_reporter_that_stops_listening_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), "").unwrap();
        std::fs::write(dir.path().join("b"), "").unwrap();
        let mut asked = 0;
        scan(dir.path(), false, |_| {
            asked += 1;
            false
        });
        assert_eq!(asked, 1);
    }
}

//! The store's files are the person's alone (S4): they map sessions to folders and keep what each
//! harness last said. The database file is made 0600 before SQLite opens it, so SQLite gives its
//! WAL and shared-memory files the same mode when it makes them; all three are set again after
//! opening all the same, in case one was made earlier under another mode.

use std::fs::{OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::Error;

const PRIVATE: u32 = 0o600;

/// Makes the file 0600 if it is missing and narrows it to 0600 if it was open to others.
pub(crate) fn create_private(path: &Path) -> Result<(), Error> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(PRIVATE)
        .open(path)
        .map_err(private(path))?;
    std::fs::set_permissions(path, Permissions::from_mode(PRIVATE)).map_err(private(path))
}

/// Sets 0600 on the file and on its `-wal` and `-shm`, those that exist.
pub(crate) fn keep_private(path: &Path) -> Result<(), Error> {
    for file in [
        path.to_path_buf(),
        beside(path, "-wal"),
        beside(path, "-shm"),
    ] {
        match std::fs::set_permissions(&file, Permissions::from_mode(PRIVATE)) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(private(&file)(error)),
        }
    }
    Ok(())
}

/// The path of one of SQLite's files beside the database: its name with `suffix` added.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn private(path: &Path) -> impl Fn(std::io::Error) -> Error {
    move |source| Error::Private {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wal_files_sit_beside_the_database_with_sqlite_names() {
        assert_eq!(
            beside(Path::new("/h/daemon.db"), "-wal"),
            PathBuf::from("/h/daemon.db-wal")
        );
    }
}

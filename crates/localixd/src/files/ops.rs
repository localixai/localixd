//! The files calls that touch one entry (list, read, write, mkdir, rename, delete): each is one
//! blocking call (run with [`blocking`], off the async threads under one deadline) that keeps its
//! path inside the root by where it really leads (`localixd-files`'s `resolve_inside` with
//! `localixd-fs`'s `real_or_nearest`, S2), then reads or changes it with `localixd-fs`. An entry
//! moved or deleted is named in its folder, which alone is resolved, so a link is moved or
//! deleted as a link and never followed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use localixd_contracts::ext::files::{
    FILE_READ_BYTES, FilesListResult, FilesWriteResult, LIST_ENTRIES,
};
use localixd_contracts::wire::SafeInt;
use localixd_core::{FilesDone, FilesFailure};
use localixd_files::entries::{kept, order};
use localixd_files::paths::{folder_of, resolve_inside};
use localixd_files::read::{ReadFile, SNIFF_BYTES, answer};
use localixd_fs::{entries, tree, write};

use super::failure::{failed, told, unresolved};

/// `work` run off the async threads, given up on after `deadline` (`localixd_fs::bounded`).
///
/// # Errors
/// What `work` failed with; the machine's failure when it was late or stopped.
pub async fn blocking<T, F>(deadline: Duration, work: F) -> Result<T, FilesFailure>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, FilesFailure> + Send + 'static,
{
    match localixd_fs::bounded(deadline, move || Ok(work())).await {
        Ok(done) => done,
        Err(error) => Err(failed(&error)),
    }
}

/// The absolute path of `path` inside `root`, refused as `outside` when it would leave it.
///
/// # Errors
/// `outside`, or `not-a-folder` when a file stands on the way, about `path`.
pub fn resolve(root: &Path, path: &str) -> Result<PathBuf, FilesFailure> {
    resolve_inside(root, path, tree::real_or_nearest).map_err(|refusal| unresolved(path, refusal))
}

/// An entry by its name in its folder, the folder resolved inside the root (`entryInside`): a
/// refusal is about the folder.
fn entry_inside(root: &Path, path: &str) -> Result<PathBuf, FilesFailure> {
    let folder = folder_of(path);
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    Ok(resolve(root, folder)?.join(name))
}

/// `files/list`: one folder's entries, folders first, at most `LIST_ENTRIES`.
///
/// # Errors
/// `outside`, `missing`, `not-a-folder` about `path`; the machine's failure.
pub fn list(root: &str, path: &str) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let folder = resolve(root, path)?;
    let (mut entries, found) =
        tree::list(&folder, LIST_ENTRIES).map_err(|error| told(root, &error))?;
    order(&mut entries);
    let (_, truncated) = kept(found);
    Ok(FilesDone::Listed(FilesListResult {
        entries,
        truncated,
        meta: None,
    }))
}

/// `files/read`: a file's size, time, hash, and its text when it is text and small enough.
///
/// # Errors
/// `outside`, `missing`, `not-a-file` about `path`; the machine's failure.
pub fn read(root: &str, path: &str) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let file = resolve(root, path)?;
    let content =
        tree::read(&file, FILE_READ_BYTES, SNIFF_BYTES).map_err(|error| told(root, &error))?;
    let read = ReadFile {
        size: content.size,
        hash: content.hash,
        bytes: content.bytes,
    };
    let answered =
        answer(read, content.modified).map_err(|error| FilesFailure::Failed(error.to_string()))?;
    Ok(FilesDone::Read(Box::new(answered)))
}

/// `files/write`: the file replaced whole with `bytes` (a write's text, or its data decoded),
/// atomically, if it is the version `base` names.
///
/// # Errors
/// `outside`, `conflict`, `not-a-file` about `path`; the machine's failure.
pub fn write(
    root: &str,
    path: &str,
    bytes: &[u8],
    base: Option<&str>,
) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let file = resolve(root, path)?;
    let written = write::replace(&file, bytes, base).map_err(|error| told(root, &error))?;
    let size = i64::try_from(written.size)
        .ok()
        .and_then(|size| SafeInt::try_from(size).ok())
        .ok_or_else(|| FilesFailure::Failed("a size the wire cannot hold".to_owned()))?;
    Ok(FilesDone::Written(FilesWriteResult {
        hash: written.hash,
        size,
        meta: None,
    }))
}

/// `files/mkdir`: a folder and the folders above it.
///
/// # Errors
/// `outside`, `exists` about `path`; `not-a-folder` about `path` or its folder; the machine's
/// failure.
pub fn mkdir(root: &str, path: &str) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let folder = resolve(root, path)?;
    entries::make_folder(&folder).map_err(|error| told(root, &error))?;
    Ok(FilesDone::Changed)
}

/// `files/rename`: an entry moved inside the root, never over one there. Its refusals come in
/// this order: where it is, that it is there, where it goes, then the move's own.
///
/// # Errors
/// `outside` (a folder out of the root, or an entry into itself), `missing`, `exists`,
/// `not-a-folder`, each about the path `moveEntry` names; the machine's failure.
pub fn rename(root: &str, from: &str, to: &str) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let source = entry_inside(root, from)?;
    entries::entry(&source).map_err(|error| told(root, &error))?;
    let target = entry_inside(root, to)?;
    entries::move_entry(&source, &target).map_err(|error| told(root, &error))?;
    Ok(FilesDone::Changed)
}

/// `files/delete`: an entry deleted for good, a folder with what it holds only when
/// `recursive`.
///
/// # Errors
/// `outside` about its folder, `missing`, `not-empty` about `path`; the machine's failure.
pub fn delete(root: &str, path: &str, recursive: bool) -> Result<FilesDone, FilesFailure> {
    let root = Path::new(root);
    let entry = entry_inside(root, path)?;
    entries::remove_entry(&entry, recursive).map_err(|error| told(root, &error))?;
    Ok(FilesDone::Changed)
}

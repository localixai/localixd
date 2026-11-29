//! Folders no git call reaches: the daemon's own files when a repository holds
//! its folder. Excluded by pathspec where a command takes paths, and filtered from what git
//! answers everywhere else.

use std::sync::Arc;

use crate::plan::{Answer, Pathspecs, Plan};

/// The hidden folders and files, by absolute real path, as the caller read them for this call
/// (what is hidden may change between calls). Cheap to clone: every operation keeps one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hide(Arc<[String]>);

impl Hide {
    /// Nothing hidden.
    #[must_use]
    pub fn nothing() -> Self {
        Self::default()
    }

    /// These absolute paths hidden, each normalized (`.`, `..` and repeated `/` resolved).
    #[must_use]
    pub fn new(paths: impl IntoIterator<Item = String>) -> Self {
        Self(paths.into_iter().map(|path| resolve("/", &path)).collect())
    }

    /// Whether nothing is hidden: then no operation asks git where its repository is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `path`, relative to `base` (or absolute), is in one of the hidden folders.
    #[must_use]
    pub fn covers(&self, base: &str, path: &str) -> bool {
        let absolute = resolve(base, path);
        self.0.iter().any(|folder| within(&absolute, folder))
    }
}

/// What of the hidden folders is in one repository, and its top, to exclude and to filter by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InRepository {
    /// The repository's top, as git printed it: already a real path, as git takes its work tree
    /// from the folder's physical path (`tests/repository.rs` holds it to that through a link).
    pub(crate) top: String,
    /// The hidden folders inside it; never empty.
    folders: Vec<String>,
}

/// The run that asks where the repository of `root` is.
pub(crate) fn locate(root: &str) -> Plan {
    Plan::new(root, ["rev-parse", "--show-toplevel"])
}

/// What of `hide` is in the repository `locate` answered; nothing when it is in none.
pub(crate) fn located(hide: &Hide, answer: &Answer) -> Option<InRepository> {
    if !answer.exited(0) {
        return None;
    }
    let top = resolve("/", answer.text().trim());
    let folders: Vec<String> = hide
        .0
        .iter()
        .filter(|folder| within(folder, &top))
        .cloned()
        .collect();
    (!folders.is_empty()).then_some(InRepository { top, folders })
}

/// The pathspecs for `paths`: as given while nothing hidden is in the repository (every path is
/// literal, [`Pathspecs::Literal`]); else each marked literal by itself and every hidden folder
/// excluded by its absolute path, for a run with pathspec magic on.
pub(crate) fn pathspecs<'p>(
    hidden: Option<&InRepository>,
    paths: impl IntoIterator<Item = &'p str>,
) -> (Vec<String>, Pathspecs) {
    let paths = paths.into_iter();
    let Some(hidden) = hidden else {
        return (paths.map(str::to_owned).collect(), Pathspecs::Literal);
    };
    let mut specs: Vec<String> = paths.map(|path| format!(":(literal){path}")).collect();
    specs.extend(excluding(hidden));
    (specs, Pathspecs::Magic)
}

/// Every hidden folder of the repository as a pathspec that leaves it out.
pub(crate) fn excluding(hidden: &InRepository) -> impl Iterator<Item = String> + '_ {
    hidden
        .folders
        .iter()
        .map(|folder| format!(":(exclude,literal){folder}"))
}

/// `path` resolved against `base` as a POSIX path, lexically: `.` and empty segments dropped,
/// `..` taking one off (never above `/`), no trailing `/` (Node's `path.resolve`).
pub(crate) fn resolve(base: &str, path: &str) -> String {
    let start = if path.starts_with('/') { "" } else { base };
    let mut parts: Vec<&str> = Vec::with_capacity(16);
    for part in start.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    let mut out = String::with_capacity(start.len() + path.len() + 1);
    for part in parts {
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Whether the resolved `path` is `folder` or inside it, by whole segments: `/a/..b` is inside
/// `/a`, so a hidden folder's entry named `..b` stays hidden.
pub(crate) fn within(path: &str, folder: &str) -> bool {
    folder == "/"
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_as_posix_does() {
        assert_eq!(resolve("/r", "a/./b//c/"), "/r/a/b/c");
        assert_eq!(resolve("/r", "../../.."), "/");
        assert_eq!(resolve("/r", "/abs/x/../y"), "/abs/y");
        assert_eq!(resolve("/r/", ""), "/r");
    }

    #[test]
    fn a_folder_holds_itself_and_what_is_below_it_by_whole_segments() {
        assert!(within("/a", "/a"));
        assert!(within("/a/b", "/a"));
        assert!(within("/a/..b", "/a"));
        assert!(!within("/ab", "/a"));
        assert!(within("/anything", "/"));
    }

    #[test]
    fn a_hidden_folder_covers_its_files_however_they_are_named() {
        let hide = Hide::new([
            "/r/.localixd/daemon.db".to_owned(),
            "/r/.localixd/logs/".to_owned(),
        ]);
        assert!(hide.covers("/r", ".localixd/daemon.db"));
        assert!(hide.covers("/r", ".localixd/../.localixd/logs/daemon.log"));
        assert!(hide.covers("/r/src", "../.localixd/logs"));
        assert!(!hide.covers("/r", ".localixd/harnesses.toml"));
        assert!(!Hide::nothing().covers("/r", "a"));
    }
}

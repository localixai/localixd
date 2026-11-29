//! How detection looks at the machine without touching it (P1): it is given a [`Snapshot`] of the
//! reads answered so far and says which it still needs ([`Read`]); the shell makes those (each with
//! `localixd-fs`'s view, bounded at 2 s, every one at once) and asks again. The reads are these:
//! list a folder, follow links, read a file's size and its first bytes. Nothing else, and never a
//! process, so finding what is installed cannot run it. A read past its deadline is answered as
//! unreadable ([`Snapshot::unreadable`]), so a path that never answers costs only what was to be
//! found through it.

use std::collections::{BTreeMap, BTreeSet};

/// One read detection needs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Read {
    /// A folder's entries.
    List(String),
    /// Where a path really leads, every link followed.
    Real(String),
    /// What is at a path, links followed.
    Stat(String),
    /// At most this many bytes from the start of a file, as UTF-8.
    Head(String, usize),
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Its name.
    pub name: String,
    /// A symbolic link (not followed).
    pub link: bool,
    /// A regular file.
    pub file: bool,
}

/// What is at a path, links followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    /// A regular file.
    pub file: bool,
    /// Its size in bytes.
    pub size: u64,
    /// Someone may run it.
    pub executable: bool,
}

/// The reads answered so far. Each answer is kept, so a path read once is never read again in
/// the same detection.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    lists: BTreeMap<String, Vec<FileEntry>>,
    reals: BTreeMap<String, Option<String>>,
    stats: BTreeMap<String, Option<FileStat>>,
    heads: BTreeMap<(String, usize), Option<String>>,
}

impl Snapshot {
    /// Nothing read yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A folder's entries (none when unreadable).
    pub fn listed(&mut self, dir: &str, entries: Vec<FileEntry>) {
        self.lists.insert(dir.to_owned(), entries);
    }

    /// Where a path leads (none when nowhere).
    pub fn realed(&mut self, path: &str, real: Option<String>) {
        self.reals.insert(path.to_owned(), real);
    }

    /// What is at a path (none when nothing).
    pub fn stated(&mut self, path: &str, stat: Option<FileStat>) {
        self.stats.insert(path.to_owned(), stat);
    }

    /// A file's first bytes (none when unreadable).
    pub fn headed(&mut self, path: &str, limit: usize, text: Option<String>) {
        self.heads.insert((path.to_owned(), limit), text);
    }

    /// `read` answered as unreadable: what a read past its deadline, or one that failed, is.
    pub fn unreadable(&mut self, read: &Read) {
        match read {
            Read::List(dir) => self.listed(dir, Vec::new()),
            Read::Real(path) => self.realed(path, None),
            Read::Stat(path) => self.stated(path, None),
            Read::Head(path, limit) => self.headed(path, *limit, None),
        }
    }
}

/// A read not answered yet: the step that needs it waits for the next round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending;

/// A snapshot looked through, every read it lacks noted.
#[derive(Debug)]
pub(crate) struct Look<'a> {
    snapshot: &'a Snapshot,
    wanted: BTreeSet<Read>,
}

impl<'a> Look<'a> {
    pub(crate) const fn new(snapshot: &'a Snapshot) -> Self {
        Self {
            snapshot,
            wanted: BTreeSet::new(),
        }
    }

    fn want<T>(&mut self, read: Read) -> Result<T, Pending> {
        self.wanted.insert(read);
        Err(Pending)
    }

    pub(crate) fn list(&mut self, dir: &str) -> Result<&'a [FileEntry], Pending> {
        match self.snapshot.lists.get(dir) {
            Some(entries) => Ok(entries),
            None => self.want(Read::List(dir.to_owned())),
        }
    }

    pub(crate) fn real(&mut self, path: &str) -> Result<Option<&'a str>, Pending> {
        match self.snapshot.reals.get(path) {
            Some(real) => Ok(real.as_deref()),
            None => self.want(Read::Real(path.to_owned())),
        }
    }

    pub(crate) fn stat(&mut self, path: &str) -> Result<Option<FileStat>, Pending> {
        match self.snapshot.stats.get(path) {
            Some(stat) => Ok(*stat),
            None => self.want(Read::Stat(path.to_owned())),
        }
    }

    pub(crate) fn head(&mut self, path: &str, limit: usize) -> Result<Option<&'a str>, Pending> {
        match self.snapshot.heads.get(&(path.to_owned(), limit)) {
            Some(text) => Ok(text.as_deref()),
            None => self.want(Read::Head(path.to_owned(), limit)),
        }
    }

    /// Whether every read so far was answered.
    pub(crate) fn complete(&self) -> bool {
        self.wanted.is_empty()
    }

    pub(crate) fn into_wanted(self) -> BTreeSet<Read> {
        self.wanted
    }
}

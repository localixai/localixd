//! A made-up file tree for detection tests. Keys are absolute paths; a [`Node::Text`] is a file's
//! text (executable unless it is a `.json`), a [`Node::Link`] a symbolic link (relative to its
//! folder, as on disk), [`Node::File`] a file said exactly. Folders are implied by the paths. A
//! read of a path in `stuck`, or inside one, is answered as unreadable, as a read past its deadline
//! is.

use std::collections::BTreeMap;

use localixd_registry::path::{dirname, resolve};
use localixd_registry::{Answer, FileEntry, FileStat, Read};

/// One node of a tree.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    Text(String),
    Link(String),
    File { text: String, executable: bool },
}

/// A text file.
pub(crate) fn text(text: impl Into<String>) -> Node {
    Node::Text(text.into())
}

/// A symbolic link.
pub(crate) fn link(to: impl Into<String>) -> Node {
    Node::Link(to.into())
}

#[derive(Debug, Clone)]
enum Kind {
    Link(String),
    File { text: String, executable: bool },
}

/// The tree, and every read it was asked, as `list /x`, `realpath /x`, `stat /x`, `head /x`.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    nodes: BTreeMap<String, Kind>,
    stuck: Vec<String>,
    pub(crate) asked: Vec<String>,
}

impl Tree {
    pub(crate) fn new(spec: Vec<(String, Node)>, stuck: &[&str]) -> Self {
        let mut nodes = BTreeMap::new();
        for (path, node) in spec {
            let kind = match node {
                Node::Text(text) => Kind::File {
                    text,
                    executable: path
                        .to_ascii_lowercase()
                        .rsplit('.')
                        .next()
                        .is_none_or(|end| end != "json"),
                },
                Node::Link(to) => Kind::Link(to),
                Node::File { text, executable } => Kind::File { text, executable },
            };
            nodes.insert(path, kind);
        }
        Self {
            nodes,
            stuck: stuck.iter().map(|path| (*path).to_owned()).collect(),
            asked: Vec::new(),
        }
    }

    fn is_dir(&self, path: &str) -> bool {
        let prefix = format!("{path}/");
        self.nodes.keys().any(|key| key.starts_with(&prefix))
    }

    fn real(&self, path: &str, depth: usize) -> Option<String> {
        if depth > 20 {
            return None;
        }
        let mut at = "/".to_owned();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            let next = if at == "/" {
                format!("/{part}")
            } else {
                format!("{at}/{part}")
            };
            match self.nodes.get(&next) {
                Some(Kind::Link(to)) => at = self.real(&resolve(dirname(&next), to), depth + 1)?,
                Some(Kind::File { .. }) => at = next,
                None if self.is_dir(&next) => at = next,
                None => return None,
            }
        }
        Some(at)
    }

    fn file_at(&self, path: &str) -> Option<(&str, bool)> {
        match self.nodes.get(&self.real(path, 0)?) {
            Some(Kind::File { text, executable }) => Some((text, *executable)),
            Some(Kind::Link(_)) | None => None,
        }
    }

    fn stuck(&self, path: &str) -> bool {
        self.stuck
            .iter()
            .any(|at| path == at || path.starts_with(&format!("{at}/")))
    }

    /// The answer to `read`, as the shell would give it.
    pub(crate) fn answer(&mut self, read: &Read) -> Answer {
        let (word, path) = match read {
            Read::List(path) => ("list", path),
            Read::Real(path) => ("realpath", path),
            Read::Stat(path) => ("stat", path),
            Read::Head(path, _) => ("head", path),
        };
        self.asked.push(format!("{word} {path}"));
        let stuck = self.stuck(path);
        match read {
            Read::List(dir) => Answer::List(if stuck { Vec::new() } else { self.list(dir) }),
            Read::Real(path) => Answer::Real(if stuck { None } else { self.real(path, 0) }),
            Read::Stat(path) => Answer::Stat(if stuck { None } else { self.stat(path) }),
            Read::Head(path, limit) => Answer::Head(if stuck {
                None
            } else {
                self.file_at(path)
                    .map(|(text, _)| text.chars().take(*limit).collect())
            }),
        }
    }

    fn list(&self, dir: &str) -> Vec<FileEntry> {
        let Some(at) = self.real(dir, 0) else {
            return Vec::new();
        };
        let prefix = format!("{at}/");
        let mut names: Vec<String> = Vec::new();
        for key in self.nodes.keys() {
            if let Some(rest) = key.strip_prefix(&prefix) {
                let name = rest.split('/').next().unwrap_or_default().to_owned();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
            .into_iter()
            .map(|name| {
                let node = self.nodes.get(&format!("{at}/{name}"));
                FileEntry {
                    link: matches!(node, Some(Kind::Link(_))),
                    file: matches!(node, Some(Kind::File { .. })),
                    name,
                }
            })
            .collect()
    }

    fn stat(&self, path: &str) -> Option<FileStat> {
        self.real(path, 0)?;
        Some(match self.file_at(path) {
            Some((text, executable)) => FileStat {
                file: true,
                size: text.len() as u64,
                executable,
            },
            None => FileStat {
                file: false,
                size: 0,
                executable: false,
            },
        })
    }
}

/// A package's manifest, as npm writes it into `node_modules/<name>/package.json`.
pub(crate) fn manifest(name: &str, bin: &serde_json::Value) -> String {
    serde_json::json!({ "name": name, "version": "9.9.9", "bin": bin }).to_string()
}

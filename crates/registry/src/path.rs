//! POSIX paths as text, worked out lexically as Node's `path` does (`join`, `resolve`, `dirname`,
//! `basename`): the registry decides where a build goes and what a link leads to from strings the
//! file system adapter read, never by asking the file system itself (P1).

/// Whether `path` is absolute (starts at `/`).
#[must_use]
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

/// `path` with `.` and `..` worked out and every run of slashes one, as Node's `normalize`
/// leaves an absolute path: `/` for the root, no slash at the end. A `..` at the root stays at
/// the root. A relative `path` is taken from `/`.
#[must_use]
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    let mut out = String::with_capacity(path.len().saturating_add(1));
    for part in &parts {
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// `rest` from `base`, as Node's `resolve(base, rest)` with an absolute `base`: an absolute
/// `rest` is itself, normalised; a relative one is under `base`.
#[must_use]
pub fn resolve(base: &str, rest: &str) -> String {
    if is_absolute(rest) {
        return normalize(rest);
    }
    let mut joined = String::with_capacity(base.len() + rest.len() + 1);
    joined.push_str(base);
    joined.push('/');
    joined.push_str(rest);
    normalize(&joined)
}

/// The folder a path is in, as Node's `dirname`: `/` for a name at the root, the path itself for
/// `/`; trailing slashes are not a name.
#[must_use]
pub fn dirname(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "." } else { "/" };
    }
    match trimmed.rfind('/') {
        Some(0) => "/",
        Some(at) => trimmed
            .get(..at)
            .map_or("/", |folder| folder.trim_end_matches('/')),
        None => ".",
    }
}

/// The last name of a path, as Node's `basename`: trailing slashes are not a name.
#[must_use]
pub fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed
        .rfind('/')
        .and_then(|at| trimmed.get(at + 1..))
        .unwrap_or(trimmed)
}

/// Whether `path` is `folder` or lies inside it, comparing the texts (both as written).
#[must_use]
pub fn inside(path: &str, folder: &str) -> bool {
    if path == folder {
        return true;
    }
    if folder.ends_with('/') {
        return path.starts_with(folder);
    }
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_paths_as_node_does() {
        assert_eq!(normalize("/a//b/./c/../d/"), "/a/b/d");
        assert_eq!(normalize("/../.."), "/");
        assert_eq!(
            resolve("/opt/x/1.0.0", "./bin/agent"),
            "/opt/x/1.0.0/bin/agent"
        );
        assert_eq!(resolve("/opt/x/1.0.0", "../../bin/sh"), "/opt/bin/sh");
        assert_eq!(resolve("/opt", "/etc/passwd"), "/etc/passwd");
        assert_eq!(dirname("/a/b/c"), "/a/b");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(dirname("/"), "/");
        assert_eq!(dirname("a"), ".");
        assert_eq!(dirname("/a/b//"), "/a");
        assert_eq!(basename("./dist/example-agent"), "example-agent");
        assert_eq!(basename("agent/"), "agent");
        assert_eq!(basename("agent"), "agent");
        assert!(inside("/home/me/.lr/agents/x", "/home/me/.lr"));
        assert!(inside("/home/me/.lr", "/home/me/.lr"));
        assert!(!inside("/home/me/.lr-bin/x", "/home/me/.lr"));
        assert!(inside("/home/me/x", "/home/me/"));
    }
}

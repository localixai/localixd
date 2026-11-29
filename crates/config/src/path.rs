//! POSIX paths as text, joined the way Node's `path.posix.join` joins them (`/home/me` and
//! `/.agent` are `/home/me/.agent`, where `std::path::Path::join` would take the second alone),
//! so a sessions folder is always the same string. Text in, text out: no file is asked.

/// Whether `path` is absolute.
#[must_use]
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

/// The parts joined with `/` and normalised, as `path.posix.join(...parts)`: empty parts are
/// skipped, `.` and `..` resolved, repeated slashes folded, a trailing slash kept.
#[must_use]
pub fn join(parts: &[&str]) -> String {
    let joined = parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("/");
    if joined.is_empty() {
        return ".".to_owned();
    }
    normalize(&joined)
}

/// `path.posix.normalize`.
#[must_use]
pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let absolute = is_absolute(path);
    let trailing = path.ends_with('/');
    let mut normal = normalize_string(path, !absolute);
    if normal.is_empty() {
        return if absolute {
            "/".to_owned()
        } else if trailing {
            "./".to_owned()
        } else {
            ".".to_owned()
        };
    }
    if trailing {
        normal.push('/');
    }
    if absolute {
        normal.insert(0, '/');
    }
    normal
}

/// Node's `normalizeString`, step for step: the segments of `path` with `.` dropped and `..`
/// taking the one before it (kept at the front of a relative path, `above`).
fn normalize_string(path: &str, above: bool) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut last_segment: usize = 0;
    let mut last_slash: Option<usize> = None;
    let mut dots: i32 = 0;
    for at in 0..=bytes.len() {
        let byte = match bytes.get(at) {
            Some(byte) => *byte,
            None if at > 0 && bytes.get(at - 1) == Some(&b'/') => break,
            None => b'/',
        };
        if byte == b'/' {
            let follows_slash = last_slash.map_or(at == 0, |slash| slash + 1 == at);
            if follows_slash || dots == 1 {
                // A repeated slash or a `.` segment: nothing to add.
            } else if dots == 2 {
                if !(out.len() >= 2 && last_segment == 2 && out.ends_with("..")) {
                    if out.len() > 2 {
                        match out.rfind('/') {
                            None => {
                                out.clear();
                                last_segment = 0;
                            }
                            Some(slash) => {
                                out.truncate(slash);
                                last_segment = segment_after_last_slash(&out);
                            }
                        }
                        last_slash = Some(at);
                        dots = 0;
                        continue;
                    } else if !out.is_empty() {
                        out.clear();
                        last_segment = 0;
                        last_slash = Some(at);
                        dots = 0;
                        continue;
                    }
                }
                if above {
                    out.push_str(if out.is_empty() { ".." } else { "/.." });
                    last_segment = 2;
                }
            } else {
                let start = last_slash.map_or(0, |slash| slash + 1);
                let segment = path.get(start..at).unwrap_or_default();
                if !out.is_empty() {
                    out.push('/');
                }
                out.push_str(segment);
                last_segment = at - start;
            }
            last_slash = Some(at);
            dots = 0;
        } else if byte == b'.' && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
    }
    out
}

/// How long the last segment of `out` is: what follows its last slash, or all of it.
fn segment_after_last_slash(out: &str) -> usize {
    out.rfind('/')
        .map_or(out.len(), |slash| out.len() - 1 - slash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_as_node_joins() {
        assert_eq!(join(&["/home/me", "/.agent"]), "/home/me/.agent");
        assert_eq!(
            join(&["/home/me/.agent", "projects"]),
            "/home/me/.agent/projects"
        );
        assert_eq!(join(&["/a//b/", "./c/../d/"]), "/a/b/d/");
        assert_eq!(join(&["a", "../../b"]), "../b");
        assert_eq!(join(&["/", "..", "x"]), "/x");
        assert_eq!(join(&["", ""]), ".");
        assert_eq!(join(&["a/.."]), ".");
        assert_eq!(join(&["a/../"]), "./");
        assert_eq!(join(&["/home/me", "foo"]), "/home/me/foo");
    }
}

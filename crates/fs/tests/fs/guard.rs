//! Paths kept inside a root, on a real tree with real links: a link out of the root is refused,
//! for a file and for a new file under it. And a property (V1): no path, `..` and links among
//! its parts, resolves inside the root while any part of it that exists leads out.

use std::path::{Path, PathBuf};

use localixd_contracts::ext::files::FilesErrorKind;
use localixd_files::paths::{Refused, inside, resolve_inside};
use localixd_fs::Error;
use localixd_fs::tree::real_or_nearest;
use proptest::prelude::*;

use super::Folder;

fn resolve(root: &Path, path: &str) -> Result<PathBuf, Refused<Error>> {
    resolve_inside(root, path, real_or_nearest)
}

fn refusal(root: &Path, path: &str) -> String {
    match resolve(root, path) {
        Ok(_) => "ok".to_owned(),
        Err(Refused::Kind(kind)) => format!("{kind:?}"),
        Err(Refused::Read(Error::NotAFolder { .. })) => "NotAFolder".to_owned(),
        Err(Refused::Read(error)) => format!("{error}"),
    }
}

/// A root with links in it: out of it, to a file outside, back into it, relative ones, a file
/// where a folder could be.
fn tree() -> (Folder, Folder) {
    let (root, outside) = (Folder::new(), Folder::new());
    outside.write("secret", "no");
    root.write("a/file", "x");
    root.link("out", &outside.path);
    root.link("leak", &outside.at("secret"));
    root.link("in", &root.at("a"));
    root.link("a/up", Path::new(".."));
    root.link("rel", Path::new("../"));
    (root, outside)
}

#[test]
fn a_link_out_of_the_root_is_refused_for_a_file_and_for_a_new_file_under_it() {
    let (root, _outside) = tree();
    let root = &root.path;
    assert_eq!(refusal(root, "out/secret"), "Outside");
    assert_eq!(refusal(root, "leak"), "Outside");
    assert_eq!(refusal(root, "out/new/file"), "Outside");
    assert_eq!(
        resolve(root, "a/new/file").ok(),
        Some(root.join("a/new/file"))
    );
    assert_eq!(refusal(root, "in/file"), "ok");
    assert_eq!(refusal(root, "a/up/a/file"), "ok");
    assert_eq!(refusal(root, "rel/x"), "Outside");
    assert_eq!(refusal(root, "a/file/under"), "NotAFolder");
    assert!(matches!(
        resolve(root, "../x"),
        Err(Refused::Kind(FilesErrorKind::Outside))
    ));
}

/// Whether any prefix of `path` under the root that exists leads out of it once its links are
/// followed: an oracle of its own, every ancestor checked rather than the nearest one.
fn leads_out(root: &Path, path: &Path) -> bool {
    path.ancestors()
        .filter(|prefix| prefix.starts_with(root))
        .filter_map(|prefix| std::fs::canonicalize(prefix).ok())
        .any(|real| !inside(&real, root))
}

fn segment() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "..", ".", "", "a", "out", "in", "up", "rel", "leak", "new", "secret", "file", "..x",
    ])
}

proptest! {
    #![proptest_config(proptest::test_runner::Config {
        cases: 256,
        rng_seed: proptest::test_runner::RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..proptest::test_runner::Config::default()
    })]

    /// A path that resolves is under the root by its segments, and no part of it that exists
    /// leads out through a link.
    #[test]
    fn no_path_resolves_through_a_link_out(parts in prop::collection::vec(segment(), 0..6)) {
        let (root, _outside) = tree();
        let path = parts.join("/");
        if let Ok(resolved) = resolve(&root.path, &path) {
            prop_assert!(inside(&resolved, &root.path), "{} by segments", resolved.display());
            prop_assert!(!leads_out(&root.path, &resolved), "{path} leads out");
        }
    }
}

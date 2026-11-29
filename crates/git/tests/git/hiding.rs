//! A repository that holds the daemon's folder: everything in it hidden,
//! files and folders, as the core's own files name them; no operation reads, stages, commits or
//! deletes one.

use localixd_contracts::ext::git::{CommitMessage, LogLimit, LogSkip};
use localixd_git::{Commit, Diff, Discard, GitError, GitPath, Hide, Log, Stage, Status, Unstage};

use super::support::{Repo, entry, root};

/// The repository with `.localixd/` holding the daemon's files, `a.txt` changed, `b.txt` and
/// `src/c.txt` new, and what is hidden: every entry of `.localixd`.
fn holding_home() -> (Repo, Hide) {
    let repo = Repo::committed();
    repo.write("src/c.txt", "three\n");
    repo.write(".localixd/daemon.db", "store");
    repo.write(".localixd/harnesses.toml", "secret = 1\n");
    repo.write(".localixd/logs/daemon.log", "what it did\n");
    repo.write("a.txt", "two\n");
    repo.write("b.txt", "new\n");
    let home = repo.path.join(".localixd");
    let hide = Hide::new(
        std::fs::read_dir(&home)
            .unwrap()
            .map(|entry| entry.unwrap().path().to_str().unwrap().to_owned()),
    );
    (repo, hide)
}

fn sorted_paths(repo: &Repo, folder: &std::path::Path, hide: &Hide) -> Vec<String> {
    let status = repo.op(Status::start(&root(folder), hide)).unwrap();
    let mut paths: Vec<String> = status.files.into_iter().map(|file| file.path).collect();
    paths.sort();
    paths
}

#[test]
fn status_names_the_persons_files_never_the_daemons() {
    let (repo, hide) = holding_home();
    let mine = ["a.txt", "b.txt", "src/c.txt"];
    assert_eq!(sorted_paths(&repo, &repo.path, &hide), mine);
    // Paths are from the repository's top, as git's `-z` status gives them.
    assert_eq!(sorted_paths(&repo, &repo.path.join("src"), &hide), mine);
}

/// A path like `.localixd/../.localixd/harnesses.toml` cannot reach an operation here: an
/// `EntryPath` refuses `..`. Staging the whole folder leaves the daemon's files out.
#[test]
fn a_diff_of_a_hidden_file_is_refused_staging_everything_leaves_them_out() {
    let (repo, hide) = holding_home();
    let root = repo.root();
    let refused = repo.op(Diff::start(
        &root,
        &entry(".localixd/daemon.db"),
        false,
        &hide,
    ));
    assert!(
        matches!(refused, Err(GitError::Hidden { .. })),
        "{refused:?}"
    );
    let through = ".localixd/../.localixd/harnesses.toml".to_owned();
    assert!(localixd_contracts::ext::files::EntryPath::try_from(through).is_err());
    repo.op(Stage::start(&root, &[GitPath::root()], &hide))
        .unwrap();
    let staged = repo.git(&["diff", "--cached", "--name-only"]);
    let mut staged: Vec<&str> = staged.lines().collect();
    staged.sort_unstable();
    assert_eq!(staged, ["a.txt", "b.txt", "src/c.txt"]);
    let made = repo.op(Commit::start(
        &root,
        &CommitMessage::try_from("all".to_owned()).unwrap(),
    ));
    assert!(made.is_ok(), "{made:?}");
    let committed = repo.git(&["show", "--name-only", "--format=", "HEAD"]);
    for name in ["daemon.db", "harnesses.toml", "daemon.log"] {
        assert!(!committed.contains(name), "{committed}");
    }
    repo.op(Unstage::start(&root, &[GitPath::root()], &hide))
        .unwrap();
    let page = repo.op(Log::start(
        &root,
        LogSkip::new(0).unwrap(),
        LogLimit::new(5).unwrap(),
    ));
    assert_eq!(page.unwrap().commits.len(), 2);
}

#[test]
fn discarding_everything_deletes_the_persons_new_files_never_the_daemons() {
    let (repo, hide) = holding_home();
    repo.op(Discard::start(&repo.root(), &[GitPath::root()], &hide))
        .unwrap();
    assert_eq!(repo.read("b.txt"), None);
    assert_eq!(repo.read("a.txt").as_deref(), Some("one\n"));
    for kept in [
        ".localixd/daemon.db",
        ".localixd/harnesses.toml",
        ".localixd/logs/daemon.log",
    ] {
        assert!(repo.read(kept).is_some(), "{kept}");
    }
}

/// git prints its work tree by its physical path (it takes it from the folder it changed into),
/// which this holds: through a link to the repository, the hidden folders, named by real path,
/// are still left out.
#[test]
fn hidden_folders_are_left_out_through_a_linked_root() {
    let (repo, hide) = holding_home();
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("linked");
    std::os::unix::fs::symlink(&repo.path, &link).unwrap();
    let top = repo.op(Status::start(&root(&link), &hide)).unwrap();
    assert!(
        top.files
            .iter()
            .all(|file| !file.path.starts_with(".localixd")),
        "{:?}",
        top.files
    );
    assert_eq!(top.files.len(), 3);
    let asked = repo.ran.borrow();
    let located = asked
        .iter()
        .any(|plan| plan.args().any(|arg| arg == "--show-toplevel"));
    assert!(located, "something hidden: the top is asked for");
}

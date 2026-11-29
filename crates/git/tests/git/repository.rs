//! Reading a real repository: its status and diffs, each operation driven to its end over the
//! person's own git.

use localixd_contracts::ext::git::{GitFile, GitState};
use localixd_git::{Diff, Hide, Status};

use super::support::{Repo, entry};
use GitState::{Modified, Renamed, Unmodified, Untracked};

#[test]
fn a_real_repository_its_branch_a_change_a_rename_staged_a_new_file() {
    let repo = Repo::committed();
    repo.write("a.txt", "two\n");
    repo.git(&["mv", "old name.txt", "new name.txt"]);
    repo.write("b.txt", "new\n");
    let status = repo
        .op(Status::start(&repo.root(), &Hide::nothing()))
        .unwrap();
    assert!(status.repository && !status.truncated);
    assert_eq!(status.branch.as_deref(), Some("main"));
    let file = |path: &str, from: Option<&str>, index, worktree| GitFile {
        path: path.to_owned(),
        from: from.map(str::to_owned),
        index,
        worktree,
    };
    assert_eq!(
        status.files,
        [
            file("a.txt", None, Unmodified, Modified),
            file("new name.txt", Some("old name.txt"), Renamed, Unmodified),
            file("b.txt", None, Untracked, Untracked),
        ]
    );
    let asked: Vec<String> = repo
        .ran
        .borrow()
        .iter()
        .map(|plan| plan.args().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(asked.len(), 1, "nothing hidden asks for no top: {asked:?}");
}

#[test]
fn a_folder_outside_any_repository_says_so() {
    let folder = Repo::folder();
    let status = folder
        .op(Status::start(&folder.root(), &Hide::nothing()))
        .unwrap();
    assert!(!status.repository && status.files.is_empty());
}

/// The index is dated back first, so git would have to rewrite it to refresh racy entries, and a
/// plain `git status` (the control) does; the read must leave it as it was.
#[test]
fn reading_the_status_never_writes_the_index() {
    let repo = Repo::committed();
    repo.write("a.txt", "two\n");
    let index = repo.path.join(".git/index");
    let dated = || {
        let ok = std::process::Command::new("touch")
            .args(["-t", "200001010000"])
            .arg(&index)
            .status()
            .unwrap();
        assert!(ok.success());
        std::fs::metadata(&index).unwrap().modified().unwrap()
    };
    let before = dated();
    repo.op(Status::start(&repo.root(), &Hide::nothing()))
        .unwrap();
    assert_eq!(
        std::fs::metadata(&index).unwrap().modified().unwrap(),
        before
    );
    let before = dated();
    repo.git(&["status", "--porcelain"]);
    assert_ne!(
        std::fs::metadata(&index).unwrap().modified().unwrap(),
        before,
        "the control: git with optional locks refreshes the index"
    );
}

#[test]
fn the_work_tree_the_index_and_a_new_file_as_all_added() {
    let repo = Repo::committed();
    repo.write("a.txt", "two\n");
    let diff = |path: &str, staged: bool| {
        let step = Diff::start(&repo.root(), &entry(path), staged, &Hide::nothing());
        repo.op(step).unwrap().diff
    };
    assert!(diff("a.txt", false).contains("-one\n+two"));
    assert_eq!(diff("a.txt", true), "");
    repo.git(&["add", "a.txt"]);
    assert!(diff("a.txt", true).contains("+two"));
    repo.write("c.txt", "fresh\n");
    assert!(diff("c.txt", false).contains("+fresh"));
}

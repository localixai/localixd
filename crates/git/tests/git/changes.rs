//! The changes a person makes to a real repository: staging, unstaging, committing, branches,
//! the log and discarding.

use localixd_contracts::ext::git::{GitErrorKind, GitState, LogLimit, LogSkip};
use localixd_git::{Branches, Checkout, Commit, Discard, GitError, Hide, Log, Stage, Unstage};

use super::support::{Repo, branch, kind, log, message, paths, state, states};
use GitState::{Added, Deleted, Modified, Unmodified, Untracked};

#[test]
fn before_the_first_commit_and_after_it() {
    let repo = Repo::new(true);
    repo.write("a.txt", "one\n");
    repo.write("b.txt", "two\n");
    let root = repo.root();
    let commit = |text: &str| repo.op(Commit::start(&root, &message(text)));
    assert_eq!(kind(commit("empty")), GitErrorKind::NothingStaged);
    repo.op(Stage::start(
        &root,
        &paths(&["a.txt", "b.txt"]),
        &Hide::nothing(),
    ))
    .unwrap();
    repo.op(Unstage::start(&root, &paths(&["b.txt"]), &Hide::nothing()))
        .unwrap();
    assert_eq!(
        states(&repo),
        [
            state("a.txt", Added, Unmodified),
            state("b.txt", Untracked, Untracked)
        ]
    );
    let first = commit("first").unwrap();
    assert!(first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()));
    repo.write("a.txt", "changed\n");
    repo.op(Stage::start(&root, &paths(&["a.txt"]), &Hide::nothing()))
        .unwrap();
    repo.op(Unstage::start(&root, &paths(&["a.txt"]), &Hide::nothing()))
        .unwrap();
    assert_eq!(
        states(&repo),
        [
            state("a.txt", Unmodified, Modified),
            state("b.txt", Untracked, Untracked)
        ]
    );
    let page = repo
        .op(Log::start(
            &root,
            LogSkip::new(0).unwrap(),
            LogLimit::new(10).unwrap(),
        ))
        .unwrap();
    assert_eq!(page.commits.len(), 1);
    let only = &page.commits[0];
    assert_eq!(
        (
            only.hash.as_str(),
            only.subject.as_str(),
            only.author.as_str()
        ),
        (first.as_str(), "first", "Test Person")
    );
    assert!(!page.more && !only.date.is_empty());
}

#[test]
fn a_deleted_file_is_staged_as_deleted() {
    let repo = Repo::new(true);
    let root = repo.root();
    repo.write("a.txt", "one\n");
    repo.op(Stage::start(&root, &paths(&["a.txt"]), &Hide::nothing()))
        .unwrap();
    repo.op(Commit::start(&root, &message("first"))).unwrap();
    std::fs::remove_file(repo.path.join("a.txt")).unwrap();
    repo.op(Stage::start(&root, &paths(&["a.txt"]), &Hide::nothing()))
        .unwrap();
    assert_eq!(states(&repo), [state("a.txt", Deleted, Unmodified)]);
}

/// The home of every test here has no git config, so the machine's own identity never counts.
#[test]
fn no_identity_of_the_person_refused_not_one_git_would_guess() {
    let repo = Repo::new(false);
    repo.write("a.txt", "one\n");
    repo.op(Stage::start(
        &repo.root(),
        &paths(&["a.txt"]),
        &Hide::nothing(),
    ))
    .unwrap();
    let refused = repo.op(Commit::start(&repo.root(), &message("first")));
    assert_eq!(kind(refused), GitErrorKind::NoIdentity);
}

/// The pathspec `:/` cannot reach git here at all: an `EntryPath` refuses an empty segment.
#[test]
fn paths_are_literal_a_glob_or_pathspec_magic_stages_nothing_else() {
    let repo = Repo::new(true);
    repo.write("a.txt", "a");
    repo.write("b.txt", "b");
    for path in ["*.txt", ":(top)a.txt", ":(glob)*"] {
        let staged = repo.op(Stage::start(
            &repo.root(),
            &paths(&[path]),
            &Hide::nothing(),
        ));
        assert_eq!(kind(staged), GitErrorKind::Failed, "{path}");
    }
    assert!(localixd_contracts::ext::files::EntryPath::try_from(":/".to_owned()).is_err());
    assert!(
        states(&repo)
            .iter()
            .all(|(_, index, _)| *index == Untracked)
    );
}

#[test]
fn outside_a_repository_said_so() {
    let folder = Repo::folder();
    folder.write("a.txt", "a");
    let staged = folder.op(Stage::start(
        &folder.root(),
        &paths(&["a.txt"]),
        &Hide::nothing(),
    ));
    assert_eq!(kind(staged), GitErrorKind::NotARepository);
    let listed = folder.op(Branches::start(&folder.root())).unwrap();
    assert!(!listed.repository && listed.branches.is_empty() && !listed.truncated);
    assert_eq!(listed.current, None);
}

#[test]
fn listed_with_the_current_one_switched_to_a_dirty_tree_in_the_way_is_refused() {
    let repo = Repo::new(true);
    repo.write("a.txt", "main\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "first"]);
    repo.git(&["branch", "feature"]);
    repo.git(&["switch", "-q", "feature"]);
    repo.write("a.txt", "feature\n");
    repo.git(&["commit", "-q", "-am", "on feature"]);
    let listed = repo.op(Branches::start(&repo.root())).unwrap();
    assert_eq!(listed.current.as_deref(), Some("feature"));
    let names: Vec<&str> = listed.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["feature", "main"]);
    let first = &listed.branches[0];
    assert!(first.ahead.get() == 0 && first.behind.get() == 0 && !first.gone);
    repo.op(Checkout::start(&repo.root(), &branch("main")))
        .unwrap();
    assert_eq!(repo.read("a.txt").as_deref(), Some("main\n"));
    repo.write("a.txt", "unsaved\n");
    match repo.op(Checkout::start(&repo.root(), &branch("feature"))) {
        Err(GitError::Refused(refusal)) => {
            assert_eq!(refusal.kind, GitErrorKind::WouldOverwrite);
            assert_eq!(refusal.paths, Some(vec!["a.txt".to_owned()]));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(repo.read("a.txt").as_deref(), Some("unsaved\n"));
    let unknown = repo.op(Checkout::start(&repo.root(), &branch("nope")));
    assert_eq!(kind(unknown), GitErrorKind::UnknownBranch);
}

#[test]
fn a_page_of_the_log_and_whether_more_follow() {
    let repo = Repo::new(true);
    for n in 1..=3 {
        repo.write("a.txt", &format!("{n}\n"));
        repo.git(&["add", "."]);
        repo.git(&["commit", "-q", "-m", &format!("commit {n}")]);
    }
    assert_eq!(log(&repo, 1, 1), (vec!["commit 2".to_owned()], true));
    assert!(!log(&repo, 2, 5).1);
    assert_eq!(
        log(&Repo::new(true), 0, 5),
        (Vec::new(), false),
        "no head yet"
    );
}

#[test]
fn tracked_files_back_to_the_index_untracked_ones_deleted_the_index_kept() {
    let repo = Repo::new(true);
    let root = repo.root();
    repo.write("a.txt", "one\n");
    repo.write("ignored.log", "keep");
    repo.write(".gitignore", "*.log\n");
    repo.git(&["add", "a.txt", ".gitignore"]);
    repo.git(&["commit", "-q", "-m", "first"]);
    repo.write("a.txt", "staged\n");
    repo.op(Stage::start(&root, &paths(&["a.txt"]), &Hide::nothing()))
        .unwrap();
    repo.write("a.txt", "unstaged\n");
    repo.write("new.txt", "new");
    let all = paths(&["a.txt", "new.txt", "ignored.log"]);
    repo.op(Discard::start(&root, &all, &Hide::nothing()))
        .unwrap();
    assert_eq!(repo.read("a.txt").as_deref(), Some("staged\n"));
    assert_eq!(repo.read("new.txt"), None);
    assert_eq!(repo.read("ignored.log").as_deref(), Some("keep"));
    assert_eq!(states(&repo), [state("a.txt", Modified, Unmodified)]);
}

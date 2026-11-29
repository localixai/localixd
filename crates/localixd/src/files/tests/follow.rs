//! The roots followed and the git folder above one: for a project inside a larger repository its
//! git folder is found above it, a worktree's by its `.git` file, and none outside a repository.
//! And what the watches tell the core of a root and of its repository's git folder, on
//! `localixd-files`'s `Watches` with no machine watch.

use std::process::Command;

use localixd_contracts::ext::files::FilesChanged;
use localixd_files::watch::{Effect, Watches};

use super::Folder;
use crate::files::follow::{Follows, Listener, git_dir_above, git_dir_to_watch};

#[tokio::test]
async fn its_git_folder_is_found_above_it_a_worktree_by_its_git_file_none_outside_a_repository() {
    let repo = Folder::new();
    std::fs::create_dir_all(repo.at("apps/web")).unwrap();
    assert_eq!(git_dir_above(&repo.at("apps/web")).await, None);
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&repo.path)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap();
    assert!(init.success());
    assert_eq!(
        git_dir_above(&repo.at("apps/web")).await,
        Some(repo.at(".git"))
    );
    std::fs::create_dir_all(repo.at("tree/sub")).unwrap();
    repo.write("tree/.git", "gitdir: ../.git/worktrees/tree\n");
    let worktree = git_dir_above(&repo.at("tree/sub")).await;
    assert_eq!(worktree, Some(repo.at(".git/worktrees/tree")));
    // The repository's top holds its own `.git`: its own watch hears it.
    assert_eq!(git_dir_to_watch(repo.root()).await, None);
    let above = git_dir_to_watch(repo.at("apps/web").to_str().unwrap().to_owned()).await;
    assert_eq!(above.as_deref(), repo.at(".git").to_str());
}

fn change(root: &str, dirs: &[&str]) -> FilesChanged {
    FilesChanged {
        root: root.to_owned(),
        dirs: Some(dirs.iter().map(|&dir| dir.to_owned()).collect()),
        git: false,
        dropped: None,
    }
}

#[test]
fn a_git_folder_shared_by_two_roots_moves_both_new_objects_alone_move_neither() {
    let (mut watches, mut follows, mut out) = (Watches::default(), Follows::default(), Vec::new());
    let web = follows
        .follow("/r/apps/web", &mut watches, &mut out)
        .unwrap();
    let api = follows
        .follow("/r/apps/api", &mut watches, &mut out)
        .unwrap();
    assert_eq!(follows.follow("/r/apps/web", &mut watches, &mut out), None);
    follows.found(
        "/r/apps/web",
        web,
        Some("/r/.git".to_owned()),
        &mut watches,
        &mut out,
    );
    follows.found(
        "/r/apps/api",
        api,
        Some("/r/.git".to_owned()),
        &mut watches,
        &mut out,
    );
    let opened = out
        .iter()
        .filter(|e| matches!(e, Effect::Open { .. }))
        .count();
    assert_eq!((opened, watches.roots()), (3, 3));
    let mut told = Follows::changed(&watches, &change("/r/.git", &["refs/heads", "objects/ab"]));
    told.sort_by(|a, b| a.root.cmp(&b.root));
    let git = |root: &str| FilesChanged {
        root: root.to_owned(),
        dirs: Some(Vec::new()),
        git: true,
        dropped: None,
    };
    assert_eq!(told, [git("/r/apps/api"), git("/r/apps/web")]);
    let objects = Follows::changed(&watches, &change("/r/.git", &["objects/ab", "logs"]));
    assert_eq!(objects.len(), 0);
    let own = Follows::changed(&watches, &change("/r/apps/web", &["src"]));
    assert_eq!(own, [change("/r/apps/web", &["src"])]);
    follows.unfollow("/r/apps/web", &mut watches, &mut out);
    let listeners: Vec<Listener> = watches.listeners("/r/.git").cloned().collect();
    assert_eq!(listeners, [Listener::Git("/r/apps/api".to_owned())]);
}

#[test]
fn a_root_dropped_is_told_so_and_its_git_folder_let_go_a_late_find_is_not_watched() {
    let (mut watches, mut follows, mut out) = (Watches::default(), Follows::default(), Vec::new());
    let first = follows.follow("/r/web", &mut watches, &mut out).unwrap();
    follows.unfollow("/r/web", &mut watches, &mut out);
    let again = follows.follow("/r/web", &mut watches, &mut out).unwrap();
    follows.found(
        "/r/web",
        first,
        Some("/r/.git".to_owned()),
        &mut watches,
        &mut out,
    );
    assert_eq!(watches.roots(), 1);
    follows.found(
        "/r/web",
        again,
        Some("/r/.git".to_owned()),
        &mut watches,
        &mut out,
    );
    assert_eq!(watches.roots(), 2);
    let listeners = vec![Listener::Root("/r/web".to_owned())];
    let told = follows.dropped(listeners, &mut watches, &mut out);
    let dropped = FilesChanged {
        root: "/r/web".to_owned(),
        dirs: None,
        git: false,
        dropped: Some(true),
    };
    assert_eq!(told, [dropped]);
    assert_eq!(watches.listeners("/r/.git").count(), 0);
    assert_eq!(
        follows.follow("/r/web", &mut watches, &mut out).map(|_| ()),
        Some(())
    );
}

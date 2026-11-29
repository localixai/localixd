//! A root's files watched on the machine: a burst is said once, as the folders it touched; git is
//! a flag, not folders; a package install is not seen; too many folders at once is said as "read
//! again". The cases that need no machine are `crates/files/tests/files/watch.rs`.

use std::time::Duration;

use localixd_files::watch::MOST_DIRS;

use super::Folder;
use super::shell::Shell;

/// Says everything the root saw so far has been said: events of one watch arrive in order, so
/// once a change names this folder, every change made before it is in `changes` already. The
/// marker is written again until it is seen: a machine's watch starts listening a moment after it
/// is opened (`FSEvents` under load), and a write before that is never said.
async fn settled(shell: &mut Shell, root: &Folder, marker: &str) {
    std::fs::create_dir_all(root.at(marker)).unwrap();
    for _ in 0..30 {
        root.write(&format!("{marker}/x"), "again");
        if shell
            .until(Duration::from_millis(300), |shell| shell.said_dir(marker))
            .await
        {
            return;
        }
    }
    panic!("the watch never said {marker}");
}

async fn watched() -> (Shell, Folder) {
    let root = Folder::new();
    let mut shell = Shell::new();
    shell.watch(&root.path).await;
    settled(&mut shell, &root, "ready").await;
    shell.changes.clear();
    (shell, root)
}

#[tokio::test]
async fn a_burst_is_said_once_as_the_folders_it_touched() {
    let (mut shell, root) = watched().await;
    for n in 0..200 {
        root.write(&format!("src/deep/f{n}.rs"), "x");
    }
    root.write("README.md", "x");
    let said = shell
        .until(Duration::from_secs(10), |shell| {
            shell.said_dir("src/deep") && shell.said_dir("")
        })
        .await;
    assert!(said, "{:?}", shell.changes);
    assert!(shell.changes.len() < 5, "{} changes", shell.changes.len());
}

#[tokio::test]
async fn git_is_a_flag_not_folders_a_package_install_is_not_seen() {
    let root = Folder::new();
    std::fs::create_dir_all(root.at(".git/refs")).unwrap();
    std::fs::create_dir_all(root.at("node_modules/pkg/lib")).unwrap();
    let mut shell = Shell::new();
    shell.watch(&root.path).await;
    settled(&mut shell, &root, "ready").await;
    shell.changes.clear();
    root.write(".git/subtree-cache/x", "x");
    settled(&mut shell, &root, "after-cache").await;
    assert!(
        shell.changes.iter().all(|change| !change.git),
        "{:?}",
        shell.changes
    );
    shell.changes.clear();
    root.write(".git/HEAD", "ref: refs/heads/main");
    root.write("node_modules/pkg/lib/index.js", "x");
    settled(&mut shell, &root, "after-head").await;
    assert!(shell.changes.iter().any(|change| change.git));
    let dirs: Vec<&String> = shell
        .changes
        .iter()
        .flat_map(|change| change.dirs.iter().flatten())
        .filter(|dir| dir.starts_with(".git") || dir.contains("pkg"))
        .collect();
    assert_eq!(dirs, Vec::<&String>::new());
}

#[tokio::test]
async fn too_many_folders_at_once_is_said_as_read_again() {
    let (mut shell, root) = watched().await;
    for n in 0..=MOST_DIRS + 5 {
        root.write(&format!("d{n}/f"), "x");
    }
    let said = shell
        .until(Duration::from_secs(10), |shell| {
            shell.changes.iter().any(|change| change.dirs.is_none())
        })
        .await;
    assert!(said, "{:?}", shell.changes);
}

#[tokio::test]
async fn a_root_that_is_not_there_is_refused_and_said_as_read_again() {
    let root = Folder::new();
    let mut shell = Shell::new();
    shell.watch(&root.at("gone")).await;
    assert_eq!(shell.changes.len(), 1);
    assert_eq!(shell.changes[0].dirs, None);
}

#[tokio::test]
async fn a_root_named_through_a_link_is_said_by_the_paths_under_that_name() {
    // `FSEvents` names paths by their real place (`/private/var/...` for `/var/...`); they come
    // back under the name the root was watched by (notify maps them), or no change would be
    // placed under its root.
    let real = Folder::new();
    let named = Folder::new();
    named.link("root", &real.path);
    let root = named.at("root");
    let mut shell = Shell::new();
    shell.watch(&root).await;
    std::fs::create_dir_all(real.at("ready")).unwrap();
    let mut said = false;
    for _ in 0..30 {
        real.write("ready/x", "again");
        said = shell
            .until(Duration::from_millis(300), |shell| shell.said_dir("ready"))
            .await;
        if said {
            break;
        }
    }
    assert!(said, "{:?}", shell.changes);
    assert!(shell.changes.iter().all(|change| change.dirs.is_some()));
}

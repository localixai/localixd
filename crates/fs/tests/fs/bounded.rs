//! Reads bounded on the machine, and what harness detection may look at: a read that fails is
//! late, and once a read answers the next asks afresh (the rest of the bound is
//! `crates/files/tests/files/bounded.rs`); through a bounded view, a read past its deadline is
//! unreadable and one still in flight is joined, not asked again, and a read that fails is
//! unreadable; the machine's files are listed, links followed, sizes and first bytes read, and a
//! path that is not there is unreadable.

use std::sync::mpsc;
use std::time::Duration;

use localixd_contracts::time::Now;
use localixd_files::bounded::{READ_DEADLINE, Reads};
use localixd_fs::view::{ViewEntry, ViewStat, head, list, real, stat};
use localixd_fs::{Error, bounded};

use super::Folder;

#[tokio::test]
async fn a_read_past_its_deadline_is_late_one_still_in_flight_is_joined_not_asked_again() {
    // A read that answers only when the test says, on the blocking pool as every read runs. The
    // deadline is short here (tokio's paused clock does not move while a blocking read runs); the
    // daemon's is `READ_DEADLINE`, and its waits are `Reads`' due moments.
    let (release, held) = mpsc::sync_channel::<()>(1);
    let mut reads: Reads<&str, u8> = Reads::new();
    assert!(reads.ask(Now::from_millis(0), "/slow", 1));
    let short = Duration::from_millis(50);
    let stuck = bounded(short, move || {
        held.recv().map_err(|_closed| Error::Late(Duration::ZERO))?;
        Ok(vec!["later"])
    });
    assert!(matches!(stuck.await, Err(Error::Late(at)) if at == short));
    let mut late = Vec::new();
    reads.on_due(Now::from_millis(0).after(READ_DEADLINE), &mut late);
    assert_eq!(late, [("/slow", 1)]);
    assert!(
        !reads.ask(Now::from_millis(2000), "/slow", 2),
        "joined, not asked again"
    );
    release.send(()).unwrap();
    assert_eq!(reads.answered(&"/slow"), [2]);
    assert!(
        reads.ask(Now::from_millis(2001), "/slow", 3),
        "answered: asked afresh"
    );
}

#[tokio::test]
async fn a_read_that_fails_answers_its_failure_not_a_value() {
    let failed = bounded(READ_DEADLINE, || {
        Err::<(), _>(Error::Io {
            op: "read",
            path: "/x".into(),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        })
    })
    .await;
    assert!(matches!(failed, Err(Error::Io { op: "read", .. })));
    let answered = bounded(READ_DEADLINE, || Ok(1)).await.unwrap();
    assert_eq!(answered, 1);
}

#[test]
fn lists_follows_links_stats_and_reads_the_first_bytes() {
    let root = Folder::new();
    std::fs::create_dir(root.at("folder")).unwrap();
    let tool = root.write("tool", "#!/bin/sh\necho hi\n");
    std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    root.write("notes.json", "{}");
    root.link("link", std::path::Path::new("tool"));
    let mut listed = list(&root.path);
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    let entry = |name: &str, link, file| ViewEntry {
        name: name.to_owned(),
        link,
        file,
    };
    assert_eq!(
        listed,
        [
            entry("folder", false, false),
            entry("link", true, false),
            entry("notes.json", false, true),
            entry("tool", false, true),
        ]
    );
    assert_eq!(real(&root.at("link")), Some(root.at("tool")));
    assert_eq!(
        stat(&root.at("link")),
        Some(ViewStat {
            file: true,
            size: 18,
            executable: true
        })
    );
    assert_eq!(
        stat(&root.at("notes.json")).map(|s| s.executable),
        Some(false)
    );
    assert_eq!(head(&root.at("tool"), 9).as_deref(), Some("#!/bin/sh"));
}

#[test]
fn a_path_that_is_not_there_is_unreadable() {
    let root = Folder::new();
    let missing = root.at("missing");
    assert_eq!(list(&missing), []);
    assert_eq!(real(&missing), None);
    assert_eq!(stat(&missing), None);
    assert_eq!(head(&missing, 8), None);
}

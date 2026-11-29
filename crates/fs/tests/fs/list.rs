//! A folder listed on the machine: folders first, then names as people sort them; links listed,
//! not followed; a folder larger than the limit cut, and saying so.

use localixd_contracts::ext::files::{FileKind, LIST_ENTRIES};
use localixd_files::entries::{kept, order};
use localixd_fs::Error;
use localixd_fs::tree::list;

use super::Folder;

#[test]
fn folders_first_then_names_as_people_sort_them_links_listed_not_followed() {
    let (root, outside) = (Folder::new(), Folder::new());
    std::fs::create_dir(root.at("src")).unwrap();
    root.write("a10.txt", "1");
    root.write("a2.txt", "22");
    root.link("link", &outside.path);
    let (mut entries, found) = list(&root.path, LIST_ENTRIES).unwrap();
    order(&mut entries);
    let seen: Vec<(&str, FileKind, Option<u64>)> = entries
        .iter()
        .map(|entry| {
            (
                entry.name.as_str(),
                entry.kind,
                entry.size.map(localixd_contracts::wire::Whole::get),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("src", FileKind::Dir, None),
            ("a2.txt", FileKind::File, Some(2)),
            ("a10.txt", FileKind::File, Some(1)),
            ("link", FileKind::Link, None),
        ]
    );
    assert!(!kept(found).1);
    assert!(entries.iter().all(|entry| entry.modified.get() > 1.0e12));
    assert!(matches!(
        list(&root.at("nope"), 10),
        Err(Error::Missing { .. })
    ));
    assert!(matches!(
        list(&root.at("a2.txt"), 10),
        Err(Error::NotAFolder { .. })
    ));
}

#[test]
fn a_folder_larger_than_the_limit_is_cut_and_says_so() {
    let root = Folder::new();
    for n in 0..=LIST_ENTRIES {
        root.write(&format!("f{n}"), "");
    }
    let (entries, found) = list(&root.path, LIST_ENTRIES).unwrap();
    assert_eq!(entries.len(), LIST_ENTRIES);
    assert_eq!(kept(found), (LIST_ENTRIES, true));
}

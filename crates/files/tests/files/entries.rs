//! A folder's entries in `files/list`'s order: folders first, then names as people sort them
//! (the reading, links listed and not followed, is `crates/fs/tests/fs/list.rs`); a folder larger
//! than the limit cut, and its count said.

use std::cmp::Ordering;

use localixd_contracts::ext::files::{FileEntry, FileKind, LIST_ENTRIES};
use localixd_contracts::wire::NonNegative;
use localixd_files::entries::{kept, natural, order};
use proptest::prelude::*;

fn entry(name: &str, kind: FileKind) -> FileEntry {
    FileEntry {
        name: name.to_owned(),
        kind,
        size: None,
        modified: NonNegative::try_from(0.0).unwrap(),
    }
}

#[test]
fn folders_first_then_names_as_people_sort_them() {
    let mut entries = vec![
        entry("link", FileKind::Link),
        entry("a10.txt", FileKind::File),
        entry("src", FileKind::Dir),
        entry("a2.txt", FileKind::File),
    ];
    order(&mut entries);
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["src", "a2.txt", "a10.txt", "link"]);
}

#[test]
fn numbers_by_value_case_not_counted_punctuation_before_digits_before_letters() {
    assert_eq!(natural("a2", "a10"), Ordering::Less);
    assert_eq!(natural("a02", "a2"), Ordering::Equal);
    assert_eq!(natural("README", "readme"), Ordering::Equal);
    assert_eq!(natural("Zeta", "alpha"), Ordering::Greater);
    assert_eq!(natural("~x", "1x"), Ordering::Less);
    assert_eq!(natural("_a", "a"), Ordering::Less);
    assert_eq!(natural("9", "a"), Ordering::Less);
    assert_eq!(natural("a", "ab"), Ordering::Less);
}

#[test]
fn a_folder_larger_than_the_limit_is_cut_and_says_so() {
    assert_eq!(kept(LIST_ENTRIES + 1), (LIST_ENTRIES, true));
    assert_eq!(kept(LIST_ENTRIES), (LIST_ENTRIES, false));
}

proptest! {
    #![proptest_config(super::config(512))]

    /// `natural` is a total order (as a sort needs): antisymmetric and transitive.
    #[test]
    fn natural_is_a_total_order(
        names in prop::collection::vec("[a-cA-C0-2_~ .é]{0,5}", 3),
    ) {
        let (a, b, c) = (&names[0], &names[1], &names[2]);
        prop_assert_eq!(natural(a, b), natural(b, a).reverse());
        if natural(a, b) != Ordering::Greater && natural(b, c) != Ordering::Greater {
            prop_assert_ne!(natural(a, c), Ordering::Greater);
        }
    }
}

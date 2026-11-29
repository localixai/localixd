//! V1 for a page: `records` gives the ids that `id_for`, one key at a time, gives, for any keys
//! seen before, any order and any repeats. Ids are random, so two stores are compared through
//! the pattern of their ids (which keys share one, which kept the id of an earlier call); the
//! batch's store then answers `id_for` and `records` again with the same ids, after a reopen too.

use std::collections::BTreeMap;

use localixd_contracts::ids::SessionId;
use localixd_contracts::store::SessionKey;
use localixd_store::SqliteStore;
use proptest::prelude::*;

use super::port::key;

const HARNESSES: &[&str] = &["claude-code", "codex"];
const SESSIONS: &[&str] = &["a", "b", "c", "d", "e", "f"];
const CWDS: &[&str] = &["/p", "/q"];

fn keys(most: usize) -> impl Strategy<Value = Vec<SessionKey>> {
    let one = (0..HARNESSES.len(), 0..SESSIONS.len(), 0..CWDS.len())
        .prop_map(|(h, s, c)| key(HARNESSES[h], SESSIONS[s], CWDS[c]));
    prop::collection::vec(one, 0..most)
}

/// Where each id first appears in `ids`: the pattern two runs with random ids must share.
fn pattern(ids: &[SessionId]) -> Vec<usize> {
    let mut first: BTreeMap<&SessionId, usize> = BTreeMap::new();
    ids.iter()
        .enumerate()
        .map(|(n, id)| *first.entry(id).or_insert(n))
        .collect()
}

fn one_by_one(store: &mut SqliteStore, keys: &[SessionKey]) -> Vec<SessionId> {
    keys.iter()
        .map(|k| {
            store
                .id_for(&k.harness, &k.harness_session, &k.cwd)
                .unwrap()
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn a_batch_gives_the_ids_one_by_one_gives(seen in keys(6), page in keys(24)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.db");
        let mut batched = SqliteStore::open(&path).unwrap();
        let mut single = SqliteStore::open_in_memory().unwrap();
        let before = (one_by_one(&mut batched, &seen), one_by_one(&mut single, &seen));
        let records = batched.records(&page).unwrap();
        let ids: Vec<SessionId> = records.iter().map(|r| r.id.clone()).collect();
        let singly = one_by_one(&mut single, &page);
        let all = |earlier: &[SessionId], now: &[SessionId]| [earlier, now].concat();
        prop_assert_eq!(pattern(&all(&before.0, &ids)), pattern(&all(&before.1, &singly)));
        for (key, record) in page.iter().zip(&records) {
            prop_assert_eq!(&record.harness, &key.harness);
            prop_assert_eq!(&record.harness_session, &key.harness_session);
        }
        prop_assert_eq!(one_by_one(&mut batched, &page), ids);
        batched.close().unwrap();
        let mut reopened = SqliteStore::open(&path).unwrap();
        prop_assert_eq!(reopened.records(&page).unwrap(), records);
    }
}

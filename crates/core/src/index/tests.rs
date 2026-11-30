//! The list's parts against simple models (V1): pages from memory return every session once in
//! order whatever the page size, a session that moves to the top between pages is neither repeated
//! nor skipped, a cursor decodes to a place or is refused as invalid params; and `Listed` follows
//! every `Created`, in the same input, whoever may hear it (the sessions answer `session/new` on
//! it). A made session entering the list at its first turn is `first_turn.rs`.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::ext::harnesses::{HarnessSource, HarnessStateKind, HarnessSummary};
use localixd_contracts::ids::{HarnessId, SessionId};
use localixd_contracts::time::Now;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

mod first_turn;

use super::listing::{Key, decode, encode, page_of};
use super::rows::{Row, Rows};
use super::{Event, Index};
use crate::harnesses::{HarnessEntry, Launch, Pool};
use crate::{ConnId, World, machine, sessions};

fn row(id: u16, moment: u8) -> Row {
    Row {
        id: SessionId::new(format!("s-{id:04}")),
        harness: HarnessId::try_from("alpha".to_owned()).unwrap_or_else(|_| unreachable!()),
        harness_session: Some(format!("h-{id}")),
        cwd: "/work".to_owned(),
        title: None,
        person_title: None,
        updated_at: format!("2026-11-28T10:00:{:02}.000Z", moment % 60),
        heard: None,
        added: 0,
    }
}

fn rows_of(made: &BTreeMap<u16, u8>) -> Rows {
    let mut rows = Rows::default();
    for (id, moment) in made {
        rows.put(row(*id, *moment));
    }
    rows
}

/// Every page from the start, `size` long, walked by their cursors.
fn walk(rows: &Rows, size: usize) -> Vec<SessionId> {
    let (mut all, mut after) = (Vec::new(), None::<Key>);
    loop {
        let (page, next) = page_of(rows.after(after.as_ref()), size);
        all.extend(page.iter().map(|row| row.id.clone()));
        match next {
            Some(next) => after = decode(&next).ok(),
            None => return all,
        }
    }
}

fn made() -> impl Strategy<Value = BTreeMap<u16, u8>> {
    proptest::collection::btree_map(0..500_u16, 0..8_u8, 0..60)
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(20_261_128),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn walking_every_page_returns_every_session_once_in_order(made in made(), size in 1..12_usize) {
        let rows = rows_of(&made);
        let mut sorted: Vec<Key> = made.iter().map(|(id, moment)| row(*id, *moment).key()).collect();
        sorted.sort();
        let ids: Vec<SessionId> = sorted.into_iter().map(|key| key.id).collect();
        prop_assert_eq!(walk(&rows, size), ids);
    }

    #[test]
    fn a_session_moved_to_the_top_between_pages_is_neither_repeated_nor_skipped(
        made in made(), size in 1..6_usize, moves in proptest::collection::vec(any::<u16>(), 0..8)
    ) {
        let mut rows = rows_of(&made);
        let (mut seen, mut after, mut moved) = (Vec::new(), None::<Key>, BTreeSet::new());
        let mut moves = moves.into_iter();
        loop {
            let (page, next) = page_of(rows.after(after.as_ref()), size);
            seen.extend(page.iter().map(|row| row.id.clone()));
            let Some(next) = next else { break };
            after = decode(&next).ok();
            if let Some(pick) = moves.next() && !made.is_empty() {
                let ids: Vec<u16> = made.keys().copied().collect();
                let id = ids[usize::from(pick) % ids.len()];
                let top = row(id, 59);
                moved.insert(top.id.clone());
                rows.update(&top.id, |row| row.updated_at = "2026-11-28T11:00:00.000Z".to_owned());
            }
        }
        let unique: BTreeSet<&SessionId> = seen.iter().collect();
        prop_assert_eq!(unique.len(), seen.len(), "a session given twice");
        for id in made.keys().map(|id| row(*id, 0).id) {
            prop_assert!(seen.contains(&id) || moved.contains(&id), "{id:?} skipped");
        }
    }

    #[test]
    fn a_cursor_decodes_to_a_place_or_is_refused_as_invalid_params(text in ".{0,40}") {
        if let Err(error) = decode(&text) {
            prop_assert_eq!(i32::from(error.code), -32602);
        }
    }

    #[test]
    fn a_cursor_it_gave_decodes_to_what_it_encoded(moment in ".{0,30}", id in ".{0,30}") {
        let key = Key { updated_at: moment, id: SessionId::new(id) };
        prop_assert_eq!(decode(&encode(&key)).ok(), Some(key));
    }

    #[test]
    fn listed_follows_every_created_in_the_same_input_whoever_hears(
        steps in proptest::collection::vec((0..3_u8, 0..6_u8, 0..3_u8, any::<bool>()), 1..40)
    ) {
        let entry = |id: &str| HarnessEntry {
            summary: HarnessSummary {
                id: HarnessId::try_from(id.to_owned()).unwrap_or_else(|_| unreachable!()),
                name: id.to_owned(),
                description: None,
                icon: None,
                state: HarnessStateKind::Ready,
                source: Some(HarnessSource::Config),
            },
            launch: Some(Launch { argv: vec![id.to_owned()], env: BTreeMap::new() }),
            sessions_dir: None,
            checked: crate::Checked::default(),
        };
        let pool = Pool::new(vec![entry("alpha"), entry("beta")], None);
        let mut world = World::new("0".to_owned(), pool, 1, 0);
        // One device that may list everything, one only somewhere no session is.
        world.peers.open(ConnId::new(1), DeviceGrant::owner());
        world.peers.initialized(ConnId::new(1), crate::Speaks::Extension);
        let elsewhere = DeviceGrant { folders: Some(vec!["/elsewhere".to_owned()]), ..DeviceGrant::owner() };
        world.peers.open(ConnId::new(2), elsewhere);
        world.peers.initialized(ConnId::new(2), crate::Speaks::Extension);
        let mut index = Index::default();
        for (harness, session, cwd, delete) in steps {
            let harness = ["alpha", "beta", "gone"][usize::from(harness)];
            let harness = HarnessId::try_from(harness.to_owned()).unwrap_or_else(|_| unreachable!());
            let session = SessionId::new(format!("s-{session}"));
            let cwd = ["/work", "/work/web", "/other"][usize::from(cwd)].to_owned();
            world.now = Now::from_millis(world.now.as_millis() + 1);
            let event = if delete {
                sessions::Event::Deleted { session: session.clone(), harness, harness_session: "h".to_owned(), cwd }
            } else {
                sessions::Event::Created { session: session.clone(), harness, harness_session: format!("h-{}", session.as_str()), cwd }
            };
            world.events.clear();
            index.own_event(&mut world, &event);
            let listed: Vec<machine::Event> = world.events.iter().cloned().collect();
            if delete {
                prop_assert!(listed.is_empty());
            } else {
                prop_assert_eq!(listed, vec![machine::Event::Index(Event::Listed(session))]);
            }
        }
    }
}

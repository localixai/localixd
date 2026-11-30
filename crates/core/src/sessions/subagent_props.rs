//! The subagents' sessions in the live table against a simple model (AGENTS.md V1), seeded by
//! proptest so a failure repeats: any run of sessions added and removed and of subagents named
//! leaves each followed subagent with the parent that named it while that parent is live, never
//! one of the harness's own sessions, and never more than the bound (S6).

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::ids::{HarnessId, SessionId};
use proptest::prelude::*;

use super::live::{Live, MOST_SUBAGENTS, Table};

#[derive(Debug, Clone)]
enum Step {
    Add(u8),
    Remove(u8),
    Follow(u8, u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0u8..6).prop_map(Step::Add),
        (0u8..6).prop_map(Step::Remove),
        (0u8..12, 0u8..6).prop_map(|(child, parent)| Step::Follow(child, parent)),
    ]
}

fn session(n: u8) -> SessionId {
    SessionId::new(format!("s-{n}"))
}

/// A harness session's name: the first six are the harness's own, the rest subagents'.
fn theirs(n: u8) -> String {
    format!("h-{n}")
}

proptest! {
    #[test]
    fn a_followed_subagent_has_its_live_parent_and_is_never_a_session_of_its_own(
        steps in prop::collection::vec(step(), 0..64),
    ) {
        let harness = HarnessId::try_from("h".to_owned()).unwrap();
        let mut table = Table::default();
        let mut live: BTreeSet<u8> = BTreeSet::new();
        let mut model: BTreeMap<u8, u8> = BTreeMap::new();
        for step in steps {
            match step {
                Step::Add(n) => {
                    if live.insert(n) {
                        table.add(session(n), Live::new(harness.clone(), theirs(n), "/".to_owned()));
                    }
                }
                Step::Remove(n) => {
                    table.remove(&session(n));
                    live.remove(&n);
                    model.retain(|_, parent| *parent != n);
                }
                Step::Follow(child, parent) => {
                    let own = live.contains(&child);
                    if live.contains(&parent) && !own && (model.len() < MOST_SUBAGENTS || model.contains_key(&child)) {
                        table.follow_subagent(&harness, &theirs(child), &session(parent));
                        model.insert(child, parent);
                    }
                }
            }
            for child in 0u8..12 {
                let expected = model.get(&child).map(|parent| session(*parent));
                prop_assert_eq!(table.parent_of(&harness, &theirs(child)), expected);
            }
        }
    }
}

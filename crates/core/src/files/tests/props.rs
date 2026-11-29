//! Writes of a few files, answered in a random order (V1): never two of one file in flight, each
//! answered once, and each file's in the order asked.

use std::collections::{BTreeMap, VecDeque};

use proptest::prelude::*;

use super::{answer, answers, caller, reads, rooted, sent_for, taken, world, write, written};
use crate::files::Files;
use crate::io::{FilesOp, ReadCall};
use crate::machine;

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x5eed_f11e),
        ..ProptestConfig::default()
    })]

    /// Writes to a few files, answered in a random order: never two of one file in flight, each
    /// answered once, and each file's in the order asked.
    #[test]
    fn writes_of_a_file_go_one_at_a_time_in_order(
        steps in proptest::collection::vec((any::<bool>(), 0..3_u8, any::<prop::sample::Index>()), 1..60)
    ) {
        let (mut files, mut world) = (Files::default(), world());
        let mut in_flight: Vec<(String, machine::Waiting, u64)> = Vec::new();
        let mut asked: BTreeMap<String, VecDeque<u64>> = BTreeMap::new();
        let mut answered: Vec<u64> = Vec::new();
        let mut next_req = 1;
        for (ask, file, pick) in steps {
            let effects = if ask || in_flight.is_empty() {
                let path = format!("f{file}");
                asked.entry(path.clone()).or_default().push_back(next_req);
                let effects = rooted(&mut files, &mut world, caller(1, next_req), write(&path, None));
                next_req += 1;
                effects
            } else {
                let (_, waiting, _) = in_flight.remove(pick.index(in_flight.len()));
                answer(&mut files, &mut world, waiting, written());
                taken(&mut world)
            };
            for (req, _) in answers(&effects) {
                answered.push(req);
            }
            for (_, call, waiting) in reads(&mut world, &effects) {
                let ReadCall::Files(call) = call else { continue };
                let FilesOp::Write { path, .. } = &call.op else { continue };
                let path = path.as_str().to_owned();
                prop_assert!(in_flight.iter().all(|(other, _, _)| *other != path), "two writes of {path}");
                let req = asked.get_mut(&path).and_then(VecDeque::pop_front).unwrap();
                prop_assert_eq!(sent_for(&waiting), req, "{} out of order", path);
                in_flight.push((path, waiting, req));
            }
        }
        while let Some((_, waiting, _)) = in_flight.pop() {
            answer(&mut files, &mut world, waiting, written());
            let effects = taken(&mut world);
            answered.extend(answers(&effects).into_iter().map(|(req, _)| req));
            for (_, call, waiting) in reads(&mut world, &effects) {
                let ReadCall::Files(call) = call else { continue };
                let FilesOp::Write { path, .. } = &call.op else { continue };
                let path = path.as_str().to_owned();
                let req = asked.get_mut(&path).and_then(VecDeque::pop_front).unwrap();
                prop_assert_eq!(sent_for(&waiting), req, "{} out of order", path);
                in_flight.push((path, waiting, req));
            }
        }
        let mut sorted = answered.clone();
        sorted.sort_unstable();
        sorted.dedup();
        prop_assert_eq!(sorted.len(), answered.len(), "a write answered twice");
        prop_assert_eq!(answered.len(), usize::try_from(next_req - 1).unwrap(), "a write never answered");
        prop_assert!(asked.values().all(VecDeque::is_empty));
    }
}

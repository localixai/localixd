//! The run's random numbers, seeded (P1, V2): the core reads no entropy, the shell passes a seed
//! from the system's at boot and a simulation passes its own, so one seed replays one run. Used
//! for what only has to be unlikely to repeat (a stream's epoch, a short id), never a secret.

/// `SplitMix64`: one 64-bit state, a full period, every output well mixed; no vendor needed for a
/// handful of numbers a run.
#[derive(Debug, Clone)]
pub(crate) struct Ids {
    state: u64,
}

impl Ids {
    pub(crate) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_gives_one_sequence() {
        let (mut one, mut two) = (Ids::new(7), Ids::new(7));
        let first: Vec<u64> = (0..4).map(|_| one.next()).collect();
        assert_eq!(first, (0..4).map(|_| two.next()).collect::<Vec<_>>());
        assert_ne!(first[0], first[1]);
        assert_ne!(Ids::new(8).next(), first[0]);
    }
}

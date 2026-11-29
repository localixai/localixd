//! The wait before a redial: doubling from the first to the longest, each one taken anywhere from
//! half of it to all of it, so daemons one drop cut off (a deploy, an instance gone) come back
//! spread out instead of in one wave. The randomness is a seeded generator,
//! an input of the machine, so one seed replays one run (V2).

use std::time::Duration;

/// Milliseconds of a duration, saturating (num-overflow-explicit).
pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// `SplitMix64`: one `u64` of state, a full period, good enough for jitter and nothing else.
#[derive(Debug, Clone)]
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The doubling wait and its jitter.
#[derive(Debug, Clone)]
pub(crate) struct Backoff {
    first: u64,
    most: u64,
    wait: u64,
    random: SplitMix,
}

impl Backoff {
    pub(crate) fn new(first: Duration, most: Duration, seed: u64) -> Self {
        let first = millis(first);
        Self {
            first,
            most: millis(most).max(first),
            wait: first,
            random: SplitMix(seed),
        }
    }

    /// The link came up: the next drop waits the first wait again.
    pub(crate) fn reset(&mut self) {
        self.wait = self.first;
    }

    /// The wait before this redial, `round(wait/2 + r * wait/2)` for `r` in `[0, 1)` (an
    /// integer form of it, `r` in steps of 2^-32); the next one doubles, up to the longest.
    pub(crate) fn next_delay(&mut self) -> Duration {
        let wait = u128::from(self.wait);
        let r = u128::from(self.random.next() >> 32);
        // (wait * 2^32 + r * wait) / 2^33, rounded half up.
        let delay = (wait * ((1 << 32) + r) + (1 << 32)) >> 33;
        self.wait = self.wait.saturating_mul(2).min(self.most);
        Duration::from_millis(u64::try_from(delay).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_wait_is_from_half_to_all_of_a_doubling_wait() {
        let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(30), 7);
        let mut wait = 1000;
        for _ in 0..12 {
            let delay = millis(backoff.next_delay());
            assert!(delay * 2 >= wait && delay <= wait, "{delay} of {wait}");
            wait = (wait * 2).min(30_000);
        }
        backoff.reset();
        assert!(millis(backoff.next_delay()) <= 1000);
    }

    #[test]
    fn one_seed_is_one_series() {
        let series = |seed| {
            let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(30), seed);
            (0..6).map(|_| backoff.next_delay()).collect::<Vec<_>>()
        };
        assert_eq!(series(3), series(3));
        assert_ne!(series(3), series(4));
    }
}

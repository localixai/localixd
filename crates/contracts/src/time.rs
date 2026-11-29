//! Time as the core sees it: a value the shell passes in with every input (P1), so a test or a
//! simulation decides what "now" is and a failing run replays exactly (V2); and the one way the
//! wire writes a moment, [`Timestamp`].

use std::time::Duration;

use crate::wire::text;

/// Milliseconds on the daemon's monotonic clock since it started. The shell maps it to the wall
/// clock where the wire needs one (`ai.localix/at`); the core only compares and adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Now(u64);

impl Now {
    /// The moment `millis` after the daemon started.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Milliseconds since the daemon started.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// The moment `after` from this one, saturating at the end of time (num-overflow-explicit).
    #[must_use]
    pub fn after(self, after: Duration) -> Self {
        let millis = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(millis))
    }
}

fn timestamp(text: &str) -> Option<&str> {
    is_timestamp(text.as_bytes()).then_some(text)
}

fn date(text: &str) -> Option<&str> {
    is_date(text.as_bytes()).then_some(text)
}

text!(
    /// A moment in UTC as zod's `iso.datetime()` takes it: `YYYY-MM-DDTHH:MM:SS`, an optional
    /// fraction of a second, and `Z`; every date a real one (February 29th only in leap years).
    /// What the daemon writes always has milliseconds, as JavaScript's `toISOString` does.
    Timestamp,
    "an ISO 8601 moment in UTC",
    timestamp
);

text!(
    /// A day as zod's `iso.date()` takes it: `YYYY-MM-DD`, a real one.
    Date,
    "an ISO 8601 date",
    date
);

impl Timestamp {
    /// The moment `millis` after the Unix epoch, written as `toISOString` writes it; `None` past
    /// the year 9999, which the format cannot say.
    #[must_use]
    pub fn from_unix_millis(millis: u64) -> Option<Self> {
        let days = millis / 86_400_000;
        let of_day = millis % 86_400_000;
        let (year, month, day) = civil(days);
        if year > 9999 {
            return None;
        }
        let (hour, minute) = (of_day / 3_600_000, of_day / 60_000 % 60);
        let (second, milli) = (of_day / 1000 % 60, of_day % 1000);
        Some(Self(format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z"
        )))
    }

    /// The moment in milliseconds after the Unix epoch (a fraction past milliseconds dropped,
    /// as JavaScript's `Date.parse` keeps milliseconds); `None` before the epoch.
    #[must_use]
    pub fn unix_millis(&self) -> Option<u64> {
        let text = self.0.as_bytes();
        let field = |from: usize, to: usize| text.get(from..to).and_then(number);
        let (year, month, day) = (field(0, 4)?, field(5, 7)?, field(8, 10)?);
        let (hour, minute, second) = (field(11, 13)?, field(14, 16)?, field(17, 19)?);
        let fraction = text
            .get(20..text.len().saturating_sub(1))
            .unwrap_or_default();
        let milli = fraction
            .iter()
            .chain(b"000")
            .take(3)
            .fold(0, |sum, digit| sum * 10 + u64::from(digit - b'0'));
        let days = days_from_civil(year, month, day)?;
        Some(days * 86_400_000 + ((hour * 60 + minute) * 60 + second) * 1000 + milli)
    }
}

/// The days from 1970-01-01 to a date (the inverse of [`civil`]); `None` before the epoch.
fn days_from_civil(year: u64, month: u64, day: u64) -> Option<u64> {
    let year = if month <= 2 {
        year.checked_sub(1)?
    } else {
        year
    };
    let era = year / 400;
    let year_of_era = year % 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    (era * 146_097 + day_of_era).checked_sub(719_468)
}

/// The date `days` after 1970-01-01, in the proleptic Gregorian calendar (the days-to-civil
/// algorithm, in unsigned arithmetic from the epoch on).
fn civil(days: u64) -> (u64, u64, u64) {
    // Shifted to 0000-03-01, so a leap day ends its year; eras are 400 years of 146097 days.
    let z = days + 719_468;
    let era = z / 146_097;
    let of_era = z % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// `digits` as a number, when every byte is an ASCII digit.
fn number(digits: &[u8]) -> Option<u64> {
    digits.iter().try_fold(0_u64, |sum, byte| {
        byte.is_ascii_digit()
            .then(|| sum * 10 + u64::from(byte - b'0'))
    })
}

fn is_date(text: &[u8]) -> bool {
    let [y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1] = text else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (
        number(&[*y0, *y1, *y2, *y3]),
        number(&[*m0, *m1]),
        number(&[*d0, *d1]),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn is_timestamp(text: &[u8]) -> bool {
    let Some((day, time)) = text.split_at_checked(10) else {
        return false;
    };
    let [b'T', h0, h1, b':', i0, i1, b':', s0, s1, rest @ ..] = time else {
        return false;
    };
    let fraction = match rest {
        [b'Z'] => true,
        [b'.', digits @ .., b'Z'] => !digits.is_empty() && digits.iter().all(u8::is_ascii_digit),
        _ => false,
    };
    let (Some(hour), Some(minute), Some(second)) = (
        number(&[*h0, *h1]),
        number(&[*i0, *i1]),
        number(&[*s0, *s1]),
    ) else {
        return false;
    };
    fraction && is_date(day) && hour < 24 && minute < 60 && second < 60
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_moment_after_the_end_of_time_is_the_end_of_time() {
        let end = Now::from_millis(u64::MAX - 1);
        assert_eq!(
            end.after(Duration::from_secs(1)),
            Now::from_millis(u64::MAX)
        );
        assert_eq!(
            Now::default().after(Duration::from_millis(5)).as_millis(),
            5
        );
    }

    #[test]
    fn a_timestamp_is_a_real_moment_in_utc() {
        for good in [
            "2026-11-28T10:00:00Z",
            "2026-11-28T10:00:00.5Z",
            "2024-02-29T23:59:59.999Z",
            "2000-02-29T00:00:00Z",
        ] {
            assert!(Timestamp::try_from(good.to_owned()).is_ok(), "{good}");
        }
        for bad in [
            "2026-11-28T10:00:00",
            "2026-11-28T10:00:00+01:00",
            "2026-11-28 10:00:00Z",
            "2026-11-28T10:00:00.Z",
            "2023-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-11-28T24:00:00Z",
            "2026-11-28T10:60:00Z",
        ] {
            assert!(Timestamp::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        assert!(Date::try_from("2024-02-29".to_owned()).is_ok());
        assert!(Date::try_from("2023-02-29".to_owned()).is_err());
        assert!(Date::try_from("2024-02-29T00:00:00Z".to_owned()).is_err());
    }

    #[test]
    fn the_epoch_and_a_leap_day_are_written_as_javascript_writes_them() {
        let at = |millis| Timestamp::from_unix_millis(millis).map(String::from);
        assert_eq!(at(0).as_deref(), Some("1970-01-01T00:00:00.000Z"));
        assert_eq!(
            at(1_709_164_800_123).as_deref(),
            Some("2024-02-29T00:00:00.123Z")
        );
        assert_eq!(
            at(253_402_300_799_999).as_deref(),
            Some("9999-12-31T23:59:59.999Z")
        );
        assert_eq!(at(253_402_300_800_000), None);
    }

    proptest! {
        /// Every moment the daemon writes parses, and the text sorts as the moments do (the
        /// model: the number of milliseconds).
        #[test]
        fn written_moments_parse_and_sort_as_their_millis(a in 0..253_402_300_800_000_u64, b in 0..253_402_300_800_000_u64) {
            let (one, two) = (Timestamp::from_unix_millis(a).unwrap(), Timestamp::from_unix_millis(b).unwrap());
            prop_assert!(Timestamp::try_from(one.as_str().to_owned()).is_ok());
            prop_assert_eq!(one.cmp(&two), a.cmp(&b));
        }

        /// A written moment reads back as the milliseconds it was written from.
        #[test]
        fn written_moments_read_back_as_their_millis(a in 0..253_402_300_800_000_u64) {
            prop_assert_eq!(Timestamp::from_unix_millis(a).unwrap().unix_millis(), Some(a));
        }
    }
}

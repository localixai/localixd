//! The numbers and literals of the wire, each taking exactly what zod takes: whole numbers within
//! what a JavaScript number holds, written as JSON writes them, and fields that are only ever
//! `true` or only ever `false`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{MAX_SAFE, WireError};

/// A whole number as JSON writes it: an integer, or a number with no fraction (`1.0`), which
/// JSON Schema's `integer` and a JavaScript reader both take; within what a JavaScript number
/// holds exactly.
struct WholeVisitor;

impl serde::de::Visitor<'_> for WholeVisitor {
    type Value = i64;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a whole number")
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<i64, E> {
        if value.unsigned_abs() <= MAX_SAFE {
            Ok(value)
        } else {
            Err(E::custom(WireError::new("a safe whole number", &value)))
        }
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<i64, E> {
        i64::try_from(value)
            .map_err(E::custom)
            .and_then(|value| self.visit_i64(value))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a whole f64 within MAX_SAFE is exactly an i64"
    )]
    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<i64, E> {
        // 2^53 - 1 as a float is exact, so the bound holds with no rounding.
        let bound = 9_007_199_254_740_991.0_f64;
        if value.fract() == 0.0 && value.abs() <= bound {
            Ok(value as i64)
        } else {
            Err(E::custom(WireError::new("a safe whole number", &value)))
        }
    }
}

/// A whole number from `MIN` to `MAX`, both included: zod's `int().min(MIN).max(MAX)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(into = "u64")]
pub struct Whole<const MIN: u64, const MAX: u64>(u64);

/// A count: any whole number a JavaScript number holds, zero included.
pub type Count = Whole<0, MAX_SAFE>;

impl<const MIN: u64, const MAX: u64> Whole<MIN, MAX> {
    /// `value` if it is in the range.
    ///
    /// # Errors
    /// [`WireError`] when it is outside `MIN..=MAX`.
    pub fn new(value: u64) -> Result<Self, WireError> {
        if (MIN..=MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(WireError::new("a whole number in range", &value))
        }
    }

    /// `VALUE`, checked when the program is built: a default or a constant of the contract.
    #[must_use]
    pub const fn constant<const VALUE: u64>() -> Self {
        const { assert!(VALUE >= MIN && VALUE <= MAX, "a constant outside its range") };
        Self(VALUE)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl<'de, const MIN: u64, const MAX: u64> Deserialize<'de> for Whole<MIN, MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = deserializer.deserialize_any(WholeVisitor)?;
        let value = u64::try_from(value).map_err(serde::de::Error::custom)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

impl<const MIN: u64, const MAX: u64> From<Whole<MIN, MAX>> for u64 {
    fn from(value: Whole<MIN, MAX>) -> Self {
        value.0
    }
}

/// A whole number of either sign a JavaScript number holds: zod's bare `int()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(into = "i64")]
pub struct SafeInt(i64);

impl<'de> Deserialize<'de> for SafeInt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(WholeVisitor).map(Self)
    }
}

impl SafeInt {
    /// The number.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl TryFrom<i64> for SafeInt {
    type Error = WireError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        if value.unsigned_abs() <= MAX_SAFE {
            Ok(Self(value))
        } else {
            Err(WireError::new("a safe whole number", &value))
        }
    }
}

/// An `i32` (a JSON-RPC error code) is always within what a JavaScript number holds.
impl From<i32> for SafeInt {
    fn from(value: i32) -> Self {
        Self(i64::from(value))
    }
}

impl From<SafeInt> for i64 {
    fn from(value: SafeInt) -> Self {
        value.0
    }
}

/// A number from `0` up, fractions included: zod's `number().nonnegative()` (a moment in
/// milliseconds, as a file system gives it).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct NonNegative(f64);

impl NonNegative {
    /// The number.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for NonNegative {
    type Error = WireError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if value >= 0.0 {
            Ok(Self(value))
        } else {
            Err(WireError::new("a number from 0", &value))
        }
    }
}

impl From<NonNegative> for f64 {
    fn from(value: NonNegative) -> Self {
        value.0
    }
}

/// A share in percent, `0` to `100`, fractions included.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Percent(f64);

impl Percent {
    /// The share.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Percent {
    type Error = WireError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if (0.0..=100.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err(WireError::new("a percent", &value))
        }
    }
}

impl From<Percent> for f64 {
    fn from(value: Percent) -> Self {
        value.0
    }
}

/// A field that is only ever `true` when it is there (`z.literal(true).optional()`): absent is
/// its other state, so `false` is refused rather than kept as a third.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct True;

/// A field that is only ever `false` (`ai.localix/approvals`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct False;

macro_rules! literal {
    ($name:ident, $value:literal) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_bool($value)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                if bool::deserialize(deserializer)? == $value {
                    Ok(Self)
                } else {
                    Err(serde::de::Error::custom(concat!(
                        "only ",
                        $value,
                        " is taken here"
                    )))
                }
            }
        }
    };
}
literal!(True, true);
literal!(False, false);

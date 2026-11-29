//! Checked texts: a string that only some strings are, parsed once at the edge
//! (api-parse-dont-validate) so a value of the type is valid wherever it goes. Each takes exactly
//! what its rule in the contract takes; lengths are counted as JavaScript counts them (UTF-16 code
//! units, zod's `.min()` and `.max()`), so a text near a bound is accepted or refused as the
//! contract says.

use serde::{Deserialize, Deserializer};

/// Why a text is not what its field takes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not {what}: {value:?}")]
pub struct TextError {
    /// What the field takes, in words (`"an environment variable name"`).
    pub what: &'static str,
    /// The text refused, as it was given.
    pub value: String,
}

/// How long `text` is as JavaScript's `length` says: UTF-16 code units.
#[must_use]
pub fn js_length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Whether `text` is `min..=max` long, as zod's `string().min(min).max(max)` counts.
#[must_use]
pub fn within(text: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&js_length(text))
}

/// Whether every byte of `rest` is an ASCII uppercase letter, digit or `_`, after a `first` that
/// `head` takes: the shape of `^[A-Z_][A-Z0-9_]*$` and its kin.
#[must_use]
pub fn upper_name(text: &str, head: fn(u8) -> bool) -> bool {
    text.as_bytes().split_first().is_some_and(|(first, rest)| {
        head(*first)
            && rest
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_')
    })
}

/// An optional field that, when present, must hold a value: zod's `.optional()` refuses `null`,
/// where serde's own `Option` reads it as absent. Used with `#[serde(default)]` for the absence.
///
/// # Errors
/// What the value's own type refuses, `null` included.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// A checked text: `$check` says whether a string is one. The type reads and writes as a plain
/// string, refusing on read what `$check` refuses.
#[macro_export]
macro_rules! checked_text {
    ($(#[$doc:meta])* $name:ident, $what:literal, $check:expr) => {
        $(#[$doc])*
        #[derive(
            Debug,
            Clone,
            PartialEq,
            Eq,
            Hash,
            PartialOrd,
            Ord,
            ::serde::Serialize,
            ::serde::Deserialize,
        )]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// The text as the file holds it.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = $crate::text::TextError;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                let check: fn(&str) -> bool = $check;
                if check(&text) {
                    Ok(Self(text))
                } else {
                    Err($crate::text::TextError {
                        what: $what,
                        value: text,
                    })
                }
            }
        }

        impl TryFrom<&str> for $name {
            type Error = $crate::text::TextError;

            fn try_from(text: &str) -> Result<Self, Self::Error> {
                Self::try_from(text.to_owned())
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_is_counted_in_utf16_units_as_zod_counts_it() {
        assert_eq!(js_length("abc"), 3);
        assert_eq!(js_length("é"), 1);
        assert_eq!(js_length("模"), 1);
        assert_eq!(js_length("😀"), 2, "outside the BMP: a surrogate pair");
        assert!(within(&"😀".repeat(40), 1, 80));
        assert!(!within(&format!("{}a", "😀".repeat(40)), 1, 80));
        assert!(!within("", 1, 80));
    }

    #[test]
    fn an_upper_name_is_its_head_then_capitals_digits_and_underscores() {
        let head = |byte: u8| byte.is_ascii_uppercase() || byte == b'_';
        for good in ["A", "_A1", "MY_AGENT_KEY"] {
            assert!(upper_name(good, head), "{good}");
        }
        for bad in ["", "a", "1A", "A-B", "A B", "Ä"] {
            assert!(!upper_name(bad, head), "{bad}");
        }
    }
}

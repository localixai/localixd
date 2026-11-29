//! A harness definition's `limits` made into the core's own [`Limits`] (R2: the core names no
//! crate but `contracts`, so it cannot take `localixd-harness`'s rules as they are): the same
//! paths and windows, the word's place counted from inside the update's own `_meta`, which is
//! all of an update the core's usage reads (D4).

use localixd_core::usage::{Limits, Named, Resets, ResetsIn, UsedOf};
use localixd_harness::rules::{self, LimitRules};

/// The core's [`Limits`] for `rules` (whose `at` begins with `_meta`, as `localixd-harness`
/// reads it); none for a window id the core would not take, which the definition's checks refuse
/// first.
#[must_use]
pub fn limits(rules: &LimitRules) -> Option<Limits> {
    let windows = rules
        .windows
        .iter()
        .map(|(name, window)| {
            let id = window.id.as_str().to_owned().try_into().ok()?;
            let named = Named {
                id,
                label: window.label.as_str().to_owned(),
            };
            Some((name.as_str().to_owned(), named))
        })
        .collect::<Option<_>>()?;
    Some(Limits {
        at: keys(rules.at.inside()),
        window: keys(rules.window.items()),
        used: keys(rules.used.items()),
        used_of: match rules.used_of {
            rules::UsedOf::One => UsedOf::One,
            rules::UsedOf::Hundred => UsedOf::Hundred,
        },
        resets: rules.resets.as_ref().map(|at| Resets {
            at: keys(at.items()),
            // A reset moment with no unit named is in seconds since the epoch, as Unix time is.
            unit: match rules.resets_in {
                Some(rules::ResetsIn::Seconds) | None => ResetsIn::Seconds,
                Some(rules::ResetsIn::Milliseconds) => ResetsIn::Milliseconds,
            },
        }),
        windows,
    })
}

/// A path's keys as plain text.
fn keys(path: &[rules::PathPart]) -> Vec<String> {
    path.iter().map(|key| key.as_str().to_owned()).collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    //! The rules as a definition writes them, made into the core's.

    use super::*;
    use serde_json::json;

    fn rules(at: &[&str]) -> LimitRules {
        serde_json::from_value(json!({
            "at": at, "window": ["kind"], "used": ["used"], "usedOf": 100,
            "resets": ["resets"],
            "windows": { "short": { "id": "five_hour", "label": "5-hour" } },
        }))
        .unwrap()
    }

    #[test]
    fn the_word_is_placed_inside_meta_and_a_reset_without_a_unit_is_in_seconds() {
        let made = limits(&rules(&["_meta", "vendor.example/limit"])).unwrap();
        assert_eq!(made.at, ["vendor.example/limit"]);
        assert_eq!(made.used_of, UsedOf::Hundred);
        assert_eq!(made.resets.unwrap().unit, ResetsIn::Seconds);
        assert_eq!(made.windows["short"].id.as_str(), "five_hour");
        assert_eq!(limits(&rules(&["_meta"])).unwrap().at, Vec::<String>::new());
    }

    #[test]
    fn rules_whose_word_is_outside_meta_are_refused_when_read() {
        let outside = serde_json::from_value::<LimitRules>(json!({
            "at": ["update", "limit"], "window": ["kind"], "used": ["used"], "usedOf": 1,
            "windows": {},
        }));
        let error = outside.unwrap_err().to_string();
        assert!(error.contains("a path that begins with _meta"), "{error}");
    }
}

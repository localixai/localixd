//! A harness definition's `limits` made into the core's own [`Limits`] (R2: the core names no
//! crate but `contracts`, so it cannot take `localixd-harness`'s rules as they are): the same
//! paths and windows, the word's place counted from inside the update's own `_meta` (all of an
//! update the core's usage reads, D4) or from inside the program's answer's `result`; an ask's
//! program given its literal argv and the base environment alone (S3).

use std::collections::BTreeMap;

use localixd_core::usage::{Ask, AskCall, Limits, Named, Resets, ResetsIn, UsedOf, WindowAt};
use localixd_harness::rules::{self, LimitRules, Names, Source};

/// The core's [`Limits`] for `rules` (whose `at` begins with `_meta`, or with `result` for an
/// ask, as `localixd-harness` reads it), an ask's program run with `base_env`; none for a window
/// id the core would not take, which the definition's checks refuse first.
#[must_use]
pub fn limits(rules: &LimitRules, base_env: &BTreeMap<String, String>) -> Option<Limits> {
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
    let (at, ask) = match &rules.source {
        Source::Stream(at) => (keys(at.inside()), None),
        Source::Ask(ask, at) => (keys(at.inside()), Some(asked(ask, base_env))),
    };
    Some(Limits {
        at,
        window: match &rules.names {
            Names::One(name) => WindowAt::One(keys(name.items())),
            Names::Each(each) => WindowAt::Each(keys(each.items())),
        },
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
        ask,
    })
}

/// The program an ask runs: its argv as written and the base environment only.
fn asked(ask: &rules::Ask, base_env: &BTreeMap<String, String>) -> Ask {
    Ask {
        argv: ask
            .command()
            .args()
            .iter()
            .map(|arg| arg.as_str().to_owned())
            .collect(),
        env: base_env.clone(),
        calls: ask
            .calls()
            .iter()
            .map(|call| AskCall {
                method: call.method.as_str().to_owned(),
                params: call.params.clone(),
                notification: call.notification,
            })
            .collect(),
    }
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
        let none = BTreeMap::new();
        let made = limits(&rules(&["_meta", "vendor.example/limit"]), &none).unwrap();
        assert_eq!(made.at, ["vendor.example/limit"]);
        assert_eq!(made.window, WindowAt::One(vec!["kind".to_owned()]));
        assert_eq!(made.used_of, UsedOf::Hundred);
        assert_eq!(made.resets.unwrap().unit, ResetsIn::Seconds);
        assert_eq!(made.windows["short"].id.as_str(), "five_hour");
        assert_eq!(made.ask, None);
        assert_eq!(
            limits(&rules(&["_meta"]), &none).unwrap().at,
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_asked_word_is_placed_inside_the_result_and_its_program_sees_the_base_environment() {
        let rules: LimitRules = serde_json::from_value(json!({
            "at": ["result"], "each": ["limits"], "used": ["used"], "usedOf": 100,
            "windows": { "primary": { "id": "five_hour", "label": "5-hour" } },
            "ask": { "command": ["agent", "serve"], "calls": [
                { "method": "hello", "notification": true },
                { "method": "limits/read", "params": { "all": true } },
            ] },
        }))
        .unwrap();
        let base = BTreeMap::from([("HOME".to_owned(), "/home/me".to_owned())]);
        let made = limits(&rules, &base).unwrap();
        assert_eq!(made.at, Vec::<String>::new());
        assert_eq!(made.window, WindowAt::Each(vec!["limits".to_owned()]));
        let ask = made.ask.unwrap();
        assert_eq!(ask.argv, ["agent", "serve"]);
        assert_eq!(ask.env, base);
        assert!(ask.calls[0].notification);
        assert_eq!(ask.calls[1].params.as_ref().unwrap()["all"], json!(true));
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

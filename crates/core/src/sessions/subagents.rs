//! `ai.localix/subagent`: an update made by or launching a subagent the harness runs in its
//! session, read by path from the harness's definition's `subagents` ([`Subagents`], D1). A path
//! whose first key is `_meta` is read in the update's own `_meta` as the harness sent it (the
//! boundary hands it over before the cut, `access::boundary::said`, D4); any other in the update
//! as it goes on. Nothing of the harness's `_meta` is passed on: only the daemon's word, put in
//! the update's own `_meta` like its place (`places.rs`), so a history page keeps it.

use localixd_contracts::meta::{LaunchId, MetaKey, SubagentLaunch, SubagentMeta};
use localixd_contracts::wire::{Meta, True};
use serde_json::{Map, Value};

use super::rules::{Match, Subagents};

/// The update's field at `path`: inside the `_meta` it came with for a path that begins with
/// `_meta`, else inside the update.
fn at<'a>(update: &'a Value, said: Option<&'a Meta>, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let (start, rest) = if first == "_meta" {
        let (key, rest) = rest.split_first()?;
        (said?.get(key)?, rest)
    } else {
        (update.get(first)?, rest)
    };
    rest.iter().try_fold(start, |value, key| value.get(key))
}

/// The text of a field: a string as it is, a number or a boolean as JSON writes it.
fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// Whether the update's field at `rule.field` is one of `rule.is`.
fn matches(rule: &Match, update: &Value, said: Option<&Meta>) -> bool {
    at(update, said, &rule.field)
        .and_then(text_of)
        .is_some_and(|text| rule.is.contains(&text))
}

/// What `rules` say of one update: its subagent's launch, whether it launches one (and of what
/// type), the report it hands back, whether its subagent went on in the background. None when
/// they say nothing of it.
pub(crate) fn subagent_of(
    rules: &Subagents,
    update: &Value,
    said: Option<&Meta>,
) -> Option<SubagentMeta> {
    let parent = at(update, said, &rules.parent)
        .and_then(text_of)
        .and_then(|id| LaunchId::try_from(id).ok());
    let launch = matches(&rules.launch, update, said).then(|| SubagentLaunch {
        name: rules
            .name
            .as_ref()
            .and_then(|path| at(update, said, path))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
    });
    let report = rules
        .report
        .as_ref()
        .filter(|(rule, _)| matches(rule, update, said))
        .and_then(|(_, text)| at(update, said, text))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let background = rules
        .background
        .as_ref()
        .filter(|rule| matches(rule, update, said))
        .map(|_| True);
    let meta = SubagentMeta {
        parent,
        launch,
        report,
        background,
    };
    (meta != SubagentMeta::default()).then_some(meta)
}

/// `update` with the daemon's `ai.localix/subagent` in its own `_meta`; a `_meta` that is not an
/// object is replaced.
pub(crate) fn stamp(update: &mut Value, meta: &SubagentMeta) {
    let (Some(object), Ok(word)) = (update.as_object_mut(), serde_json::to_value(meta)) else {
        return;
    };
    let carried = object
        .entry("_meta")
        .or_insert_with(|| Value::Object(Map::new()));
    if !carried.is_object() {
        *carried = Value::Object(Map::new());
    }
    if let Some(carried) = carried.as_object_mut() {
        carried.insert(MetaKey::Subagent.as_str().to_owned(), word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn path(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    fn matching(field: &[&str], is: &str) -> Match {
        Match {
            field: path(field),
            is: vec![is.to_owned()],
        }
    }

    fn rules() -> Subagents {
        Subagents {
            parent: path(&["_meta", "vendor", "parent"]),
            launch: matching(&["rawInput", "tool"], "spawn"),
            name: Some(path(&["rawInput", "agent"])),
            report: Some((
                matching(&["rawInput", "tool"], "report"),
                path(&["rawInput", "text"]),
            )),
            background: Some(matching(&["rawOutput", "status"], "background")),
        }
    }

    fn said(value: &Value) -> Meta {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn a_launch_names_its_type_and_its_background_and_a_parent_is_read_in_meta() {
        let update = json!({ "sessionUpdate": "tool_call", "toolCallId": "c1",
            "rawInput": { "tool": "spawn", "agent": "explore" },
            "rawOutput": { "status": "background" } });
        let meta = subagent_of(&rules(), &update, None).unwrap();
        assert_eq!(
            serde_json::to_value(&meta).unwrap(),
            json!({ "launch": { "name": "explore" }, "background": true })
        );
        let child = json!({ "sessionUpdate": "agent_message_chunk" });
        let meta = said(&json!({ "vendor": { "parent": "c1" } }));
        let word = subagent_of(&rules(), &child, Some(&meta)).unwrap();
        assert_eq!(
            serde_json::to_value(&word).unwrap(),
            json!({ "parent": "c1" })
        );
    }

    #[test]
    fn a_report_is_read_and_an_update_of_nothing_says_nothing() {
        let update = json!({ "rawInput": { "tool": "report", "text": "done" } });
        let word = subagent_of(&rules(), &update, None).unwrap();
        assert_eq!(word.report.as_deref(), Some("done"));
        let plain = json!({ "sessionUpdate": "tool_call", "rawInput": { "tool": "read" } });
        assert_eq!(subagent_of(&rules(), &plain, None), None);
        // A `_meta` path is never read from the update as it goes on (cut at the boundary).
        let cut = json!({ "_meta": { "vendor": { "parent": "c1" } } });
        assert_eq!(subagent_of(&rules(), &cut, None), None);
    }

    #[test]
    fn the_word_is_stamped_beside_what_the_update_carries() {
        let mut update = json!({ "_meta": { "traceparent": "t" } });
        let word = SubagentMeta {
            parent: LaunchId::try_from("c1".to_owned()).ok(),
            ..SubagentMeta::default()
        };
        stamp(&mut update, &word);
        assert_eq!(
            update["_meta"],
            json!({ "traceparent": "t", "ai.localix/subagent": { "parent": "c1" } })
        );
    }
}

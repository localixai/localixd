//! A device's allow, ask and deny lists changed: the capabilities named put on one list and taken
//! off the other two, over its profile.

use std::path::Path;

use localixd_contracts::access::Capability;

use super::DevicesError;
use super::edit::change_device;
use crate::devices_command::RuleList;

/// `devices allow|ask|deny`: the capabilities put on one of the device's lists and taken off
/// the other two.
///
/// # Errors
/// [`DevicesError::Refused`] for a word no capability is (said before any file is read), or a
/// device neither listed nor `local`; the files' errors.
pub fn rule_device(
    home: &Path,
    id: &str,
    list: RuleList,
    words: &[String],
) -> Result<(), DevicesError> {
    let capabilities = capabilities_of(words)?;
    change_device(home, id, |entry| {
        for (each, held) in [
            (RuleList::Allow, &mut entry.allow),
            (RuleList::Ask, &mut entry.ask),
            (RuleList::Deny, &mut entry.deny),
        ] {
            let mut next: Vec<Capability> = held
                .take()
                .unwrap_or_default()
                .into_iter()
                .filter(|capability| !capabilities.contains(capability))
                .collect();
            if each == list {
                for capability in &capabilities {
                    if !next.contains(capability) {
                        next.push(*capability);
                    }
                }
            }
            *held = (!next.is_empty()).then_some(next);
        }
        Ok(())
    })
}

/// A capability's name on the wire (`files.read`).
#[must_use]
pub fn capability_name(capability: Capability) -> String {
    serde_json::to_value(capability)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn capabilities_of(words: &[String]) -> Result<Vec<Capability>, DevicesError> {
    let parsed: Vec<Option<Capability>> = words
        .iter()
        .map(|word| serde_json::from_value(serde_json::Value::String(word.clone())).ok())
        .collect();
    let unknown: Vec<&str> = words
        .iter()
        .zip(&parsed)
        .filter(|(_, capability)| capability.is_none())
        .map(|(word, _)| word.as_str())
        .collect();
    if unknown.is_empty() {
        return Ok(parsed.into_iter().flatten().collect());
    }
    let every: Vec<String> = Capability::ALL.into_iter().map(capability_name).collect();
    Err(DevicesError::Refused(format!(
        "unknown capability {}; one of {}",
        unknown.join(", "),
        every.join(", ")
    )))
}

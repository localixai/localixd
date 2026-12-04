//! Entries the daemon adds to the ACP registry it reads: agents submitted to the registry and not
//! listed by it yet, so a person can add them as they add any other, checked against the same
//! SHA-256 (AGENTS.md D1: an agent is data, `data/extra.json`, in the registry's own form). An
//! entry the registry lists under the same id, well read or not, is the registry's: the extra one
//! goes away by itself once the registry takes it.

use serde_json::Value;

use crate::entry::Entry;
use crate::parse::{Parsed, parse_registry};

/// The list as built in.
const BUILT_IN: &str = include_str!("../data/extra.json");

/// The built-in entries; a damaged list is no list (its test keeps it whole).
#[must_use]
pub fn built_in() -> Vec<Entry> {
    serde_json::from_str::<Value>(BUILT_IN)
        .ok()
        .and_then(|json| parse_registry(&json).ok())
        .map_or_else(Vec::new, |parsed| parsed.entries)
}

/// `parsed` with each of `extra` the registry does not list, after the registry's own.
#[must_use]
pub fn enriched(mut parsed: Parsed, extra: Vec<Entry>) -> Parsed {
    for entry in extra {
        let listed = parsed.entries.iter().any(|own| own.id == entry.id)
            || parsed.refused.iter().any(|own| own.id == entry.id);
        if !listed {
            parsed.entries.push(entry);
        }
    }
    parsed
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a broken fixture is the test's failure"
)]
mod tests {
    use serde_json::json;

    use super::{BUILT_IN, built_in, enriched};
    use crate::parse::parse_registry;

    #[test]
    fn the_built_in_list_reads_whole() {
        let json = serde_json::from_str(BUILT_IN).unwrap();
        let parsed = parse_registry(&json).unwrap();
        assert!(parsed.refused.is_empty(), "{:?}", parsed.refused);
        assert_ne!(parsed.entries.len(), 0);
        assert_eq!(built_in(), parsed.entries);
    }

    #[test]
    fn an_extra_entry_comes_after_the_registrys_unless_the_registry_lists_its_id() {
        let extra = built_in();
        let id = extra[0].id.clone();
        let other = json!({ "agents": [{ "id": "other", "name": "Other", "version": "1.0.0",
            "description": "d", "distribution": { "npx": { "package": "other@1.0.0" } } }] });
        let added = enriched(parse_registry(&other).unwrap(), extra.clone());
        assert_eq!(added.entries.len(), 2);
        assert_eq!(added.entries[1].id, id);

        let mut taken = extra[0].clone();
        taken.name = "The registry's own".to_owned();
        let listed = crate::parse::Parsed {
            entries: vec![taken.clone()],
            refused: Vec::new(),
        };
        assert_eq!(enriched(listed, extra.clone()).entries, vec![taken]);

        let refused = json!({ "agents": [{ "id": id }] });
        let refused = enriched(parse_registry(&refused).unwrap(), extra);
        assert!(
            refused.entries.is_empty(),
            "a refused entry of its id is still the registry's"
        );
    }
}

//! The registry as last fetched, kept in the daemon's home as `registry.cache.json`, so that
//! finding installed agents at start needs no network. It is fetched again only when asked
//! (`harness available`, `harness add`, a client's refresh), never on a timer (E5). Icons are kept
//! beside the entries, as fetched, keyed by the address they came from; whoever shows one checks it
//! first (S5).

use std::collections::BTreeMap;

use localixd_harness::definition::Icon;
use localixd_harness::text::within;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::archive::CACHE_MAX_BYTES;
use crate::detect::Detected;
use crate::entry::Entry;
use crate::parse::parse_entry;

/// The cache's file name in the daemon's home.
pub const REGISTRY_CACHE_FILE: &str = "registry.cache.json";

/// An icon as fetched, and the address it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedIcon {
    /// The address.
    pub from: String,
    /// The SVG, at most 16 KiB (as JavaScript counts characters).
    pub svg: String,
}

/// The registry as last fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryCache {
    /// Where it was fetched from.
    pub url: String,
    /// When, as `toISOString` writes it.
    pub fetched_at: String,
    /// Its entries, each checked again when read back.
    pub entries: Vec<Entry>,
    /// The icons of found harnesses, by entry id.
    pub icons: BTreeMap<String, CachedIcon>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawCache {
    url: String,
    fetched_at: String,
    entries: Vec<Value>,
    icons: BTreeMap<String, CachedIcon>,
}

impl RegistryCache {
    /// The cache read back from its text; none when damaged or oversized, never an error: the
    /// next refresh replaces it. An entry that no longer reads well is left out, the others kept.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() as u64 > CACHE_MAX_BYTES {
            return None;
        }
        let raw: RawCache = serde_json::from_str(text).ok()?;
        if raw.icons.values().any(|icon| !within(&icon.svg, 0, 16_384)) {
            return None;
        }
        Some(Self {
            url: raw.url,
            fetched_at: raw.fetched_at,
            entries: raw
                .entries
                .iter()
                .filter_map(|entry| parse_entry(entry).ok())
                .collect(),
            icons: raw.icons,
        })
    }

    /// The text written to the file: one line of JSON.
    #[must_use]
    pub fn print(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The cache after a fetch of `entries` from `url` at `fetched_at`, keeping the icons of
    /// `before` still valid: the same id, its icon at the same address.
    #[must_use]
    pub fn refreshed(
        before: Option<&Self>,
        url: &str,
        fetched_at: String,
        entries: Vec<Entry>,
    ) -> Self {
        let mut icons = BTreeMap::new();
        for entry in &entries {
            let kept = before.and_then(|cache| cache.icons.get(&entry.id));
            if let Some(icon) =
                kept.filter(|icon| entry.icon.as_deref() == Some(icon.from.as_str()))
            {
                icons.insert(entry.id.clone(), icon.clone());
            }
        }
        Self {
            url: url.to_owned(),
            fetched_at,
            entries,
            icons,
        }
    }

    /// The entries of found harnesses whose icon the cache does not hold yet.
    #[must_use]
    pub fn icons_missing(&self, detected: &[Detected]) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|entry| {
                detected
                    .iter()
                    .any(|found| found.definition.id.as_str() == entry.id)
                    && entry.icon.is_some()
                    && !self.icons.contains_key(&entry.id)
            })
            .collect()
    }

    /// Each found harness with the icon the cache holds for it, as fetched; the configuration
    /// checks it (S5) where the sources merge.
    #[must_use]
    pub fn with_icons(&self, detected: Vec<Detected>) -> Vec<Detected> {
        detected
            .into_iter()
            .map(|mut harness| {
                let icon = self.icons.get(harness.definition.id.as_str());
                if let Some(icon) = icon.and_then(|icon| Icon::try_from(icon.svg.clone()).ok()) {
                    harness.definition.icon = Some(icon);
                }
                harness
            })
            .collect()
    }
}

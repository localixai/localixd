//! Searching a root by name (`files/search`).

use serde::{Deserialize, Serialize};

use super::paths::Root;
use crate::wire::{Meta, Whole, chars_within, present, text};

/// The most matches a search answers.
pub const SEARCH_LIMIT: u64 = 200;
/// The most files a search looks at in one root; past it, `truncated`.
pub const SEARCH_FILES: usize = 200_000;

/// What a search found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    /// A file.
    File,
    /// A folder.
    Dir,
}

/// One match of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct SearchMatch {
    /// Its path, relative to the root.
    pub path: String,
    /// What it is.
    pub kind: MatchKind,
}

fn query(text: &str) -> Option<&str> {
    chars_within(text, 0, 256).then_some(text)
}

text!(
    /// What a search looks for in names, at most 256 characters.
    SearchQuery,
    "a search query",
    query
);

/// How many matches a search answers.
pub type SearchLimit = Whole<1, SEARCH_LIMIT>;

/// `_ai.localix/files/search`'s params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesSearchParams {
    /// The folder.
    pub root: Root,
    /// What names must match; empty answers the shortest paths.
    pub query: SearchQuery,
    /// The most matches; 50 when not said.
    #[serde(default = "fifty")]
    pub limit: SearchLimit,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

const fn fifty() -> SearchLimit {
    SearchLimit::constant::<50>()
}

/// `_ai.localix/files/search`'s result, best first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FilesSearchResult {
    /// The matches.
    pub matches: Vec<SearchMatch>,
    /// Not every file of the root was looked at: the walk stopped at [`SEARCH_FILES`].
    pub truncated: bool,
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(SearchMatch, FilesSearchParams, FilesSearchResult,);

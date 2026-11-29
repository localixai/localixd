//! `localixd licenses`: the licences and notices of the third-party code this executable holds,
//! embedded from `THIRD_PARTY_NOTICES.txt` at the workspace's root, which `scripts/notices` makes
//! from the cargo graph (never edited by hand).

/// What `localixd licenses` prints.
pub const NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.txt");

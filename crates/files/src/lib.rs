//! A folder's files, layer 1 and sans-IO (AGENTS.md R2, P1): the rules of `site/content/docs/protocol.md`,
//! "Methods of the extension" (`_ai.localix/files/*`), with the reading, the watching and git left
//! to the adapters (`localixd-fs`, `localixd-process`), which this crate never names.
//!
//! - [`paths`]: a path kept inside its root (never by `..` or a link), given where it really
//!   leads by the caller.
//! - [`rank`], [`listing`], [`listings`]: search, a root's listing from git's output or a walk,
//!   and the listings the keystrokes of one query share.
//! - [`entries`]: a folder's entries in the order `files/list` answers them.
//! - [`git_dir`]: a root's git folder named by a worktree's `.git` file, and the changes of a
//!   git folder that move the repository.
//! - [`read`], [`tail`], [`bounded`]: what a bounded read reads and what its bytes mean; a
//!   harness's session file followed by its offset, whole lines only; one read in flight per path
//!   and every wait given up on at its due moment.
//! - [`watch`]: the machine's watch events folded into changes, each said at a due moment, never
//!   on a period (E5); the watch kept up after a failure.
//!
//! Strings are measured and ordered as JavaScript does (UTF-16), so a position or an order on
//! the wire means the same to a JavaScript client.

pub mod bounded;
pub mod entries;
pub mod git_dir;
pub mod listing;
pub mod listings;
pub mod paths;
pub mod rank;
pub mod read;
pub mod tail;
pub mod watch;

mod units;

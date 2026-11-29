//! A folder's repository, layer 1 and sans-IO (AGENTS.md R2, P1): what to ask the person's own
//! git and what its answers mean. Nothing here runs git: each call is an operation ([`Op`]) that
//! names its next run as a [`Plan`] (literal argv, `GIT_LITERAL_PATHSPECS`, no optional locks,
//! runs of at most 64 KiB of paths, a deadline and an output limit) and is handed the
//! [`Answer`]; the shell runs each plan with `localixd-process`, a test with a scripted git.
//!
//! - [`Status`]: `status --porcelain=v2 -z` ([`parse_status`]); [`Diff`]: one file's diff;
//!   [`Branches`] and [`Log`]: the refs and a page of history;
//! - [`Stage`], [`Unstage`], [`Commit`], [`Checkout`], [`Discard`]: the changes a person makes,
//!   refused as the wire's [`GitRefusal`](localixd_contracts::ext::git::GitRefusal);
//! - [`Hide`]: folders no call reaches (the daemon's own files in a repository).

mod change;
mod checkout;
mod commit;
mod diff;
mod error;
mod hide;
mod plan;
mod porcelain;
mod refs;
mod status;

pub use change::{BATCH_BYTES, GitPath, Stage, Unstage, batches};
pub use checkout::{Checkout, Discard};
pub use commit::Commit;
pub use diff::Diff;
pub use error::GitError;
pub use hide::Hide;
pub use plan::{
    Answer, CHECKOUT_DEADLINE, COMMIT_DEADLINE, Exit, OUTPUT_BYTES, Op, Pathspecs, Plan,
    READ_DEADLINE, Step, drive, environment,
};
pub use porcelain::{Branch, Parsed, parse_status};
pub use refs::{Branches, Log, parse_branches, parse_log};
pub use status::{Status, result};

//! The slots of the I/O the core will ask for and hear about beyond clients, harnesses and the
//! store: bounded reads and git (the files, git and machine calls, a harness's program asked for
//! its usage) and watches (the session index's
//! outside changes). Each is fixed in [`Input`](crate::Input) and [`Effect`](crate::Effect) now so
//! the family that fills it touches only its own file here; until then each is a type with no
//! value, which the shell matches with an empty `match` and so can never be handed.

mod ask;
mod devices;
mod files;
mod files_call;
mod git;
mod harness_change;
mod machine_facts;
mod watch;

pub use ask::{ASK_LINES, Ask, AskCall, AskFailure, Conversation, Heard};
pub use devices::{DevicesAnswer, DevicesAsk};
pub use files::{FolderRead, Print, ReadAnswer, ReadCall};
pub use files_call::{FilesCall, FilesDone, FilesFailure, FilesOp};
pub use git::{GitAnswer, GitCall, GitDone, GitFailure, GitOp};
pub use harness_change::{ChangeFailure, HarnessChange};
pub use machine_facts::MachineFacts;
pub use watch::{WatchCall, WatchEvent};

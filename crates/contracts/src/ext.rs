//! The daemon's additions to ACP: the methods named `_ai.localix/*` a client calls ([`methods`]),
//! the one the daemon calls on a client, the notifications it sends, and the error data of its
//! codes. Their JSON Schema, `ai.localix.schema.json` (`tests/fixtures/`), is the source of truth,
//! which the web's contract follows too: `tests/schema.rs` holds every type here to it, both ways,
//! so a change on either side fails until the other follows.
//!
//! Shapes are what the daemon accepts and may send, so unknown fields are read past (serde's
//! default), as ACP asks of every reader; an optional field, when present, holds a value
//! (`null` is refused, as zod's `.optional()` refuses it).

use serde::{Deserialize, Serialize};

use crate::wire::{Meta, present};

pub mod contract;
pub mod devices;
pub mod files;
pub mod git;
mod git_change;
pub mod harnesses;
pub mod machine;
pub mod manage;
pub mod methods;
pub mod notifications;
mod paths;
mod search;
pub mod sessions;
pub mod sign_in;
pub mod usage;

/// Params that carry nothing but ACP's `_meta`, and results that answer nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Bare {
    /// ACP's extension space.
    #[serde(rename = "_meta", default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
}

crate::wire::objects!(Bare,);

//! A harness definition as data: how to run one harness (literal argv, the environment it is given
//! and may see, the commands it needs), its icon, its `unguardedModes`, where it keeps its
//! sessions and how it says a plan window's use (`limits`: in its stream's `_meta`, or in the
//! answer of its own program asked over stdio), with the checks every
//! definition is held to wherever it came from: `harnesses.toml`, `harnesses.installed.json` or
//! the ACP registry. The daemon has no harness of its own (D1): every one is a person's data.
//! Layer 1 and sans-IO (R2, P1).

pub mod definition;
pub mod limits;
pub mod rules;
pub mod text;
pub mod url;

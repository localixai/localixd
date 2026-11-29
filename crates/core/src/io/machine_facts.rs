//! What this machine is, as the shell reads it for `_ai.localix/machine/info`: read anew at each
//! ask, as the person may have renamed the machine since. The daemon's own part (its version, start
//! and uptime) is the core's.

use localixd_contracts::ext::machine::MachineName;
use localixd_contracts::wire::Count;

/// The machine's facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineFacts {
    /// The system as Node names it (`darwin`, `linux`).
    pub os: String,
    /// Its own name and version (`macOS 26.1`), when the system says them.
    pub os_name: Option<String>,
    /// The kernel's release (`uname -r`).
    pub kernel: String,
    /// The processor's architecture as Node names it (`arm64`, `x64`).
    pub arch: String,
    /// The name the machine goes by (the one its person gave it, else its host name's first
    /// label, else what the system is called plainly).
    pub name: MachineName,
    /// The network's name for it.
    pub hostname: String,
    /// Logical processors.
    pub cpus: Count,
    /// Memory, in bytes.
    pub memory: Count,
}

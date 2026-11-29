//! Whether a call's target is inside what a device was granted: its folders by whole path
//! components, its harnesses by id. Lexical: the folders compared are the real paths the daemon
//! read at the edge (S2).

use super::{AskTarget, Capability, Decision, DeviceGrant};

/// The components of an absolute path once `.`, `..` and repeated `/` are read as a path is
/// walked (`..` at the root stays there, as the system has it); none for a relative path.
fn components(path: &str) -> Option<Vec<&str>> {
    let rest = path.strip_prefix('/')?;
    let mut out = Vec::with_capacity(rest.len() / 8 + 1);
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            name => out.push(name),
        }
    }
    Some(out)
}

/// Whether `path` is `folder` or inside it, both absolute, compared by whole components (`/r2`
/// is not inside `/r`, `/r/../x` is not inside `/r`). A relative path is inside nothing.
#[must_use]
pub fn within(path: &str, folder: &str) -> bool {
    match (components(path), components(folder)) {
        (Some(path), Some(folder)) => path.starts_with(&folder),
        _ => false,
    }
}

/// `path` written as the system walks it: absolute, no `.`, `..` or repeated `/`, no trailing
/// `/` but the root's; none for a relative path.
#[must_use]
pub fn normal(path: &str) -> Option<String> {
    let parts = components(path)?;
    let mut out = String::with_capacity(path.len());
    for part in &parts {
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    Some(out)
}

impl Capability {
    /// The capability as the wire and `access.toml` name it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionsRead => "sessions.read",
            Self::SessionsPrompt => "sessions.prompt",
            Self::SessionsApprove => "sessions.approve",
            Self::SessionsCancel => "sessions.cancel",
            Self::SessionsStart => "sessions.start",
            Self::SessionsConfigure => "sessions.configure",
            Self::SessionsDelete => "sessions.delete",
            Self::FsBrowse => "fs.browse",
            Self::FilesRead => "files.read",
            Self::FilesWrite => "files.write",
            Self::GitWrite => "git.write",
            Self::UsageRead => "usage.read",
            Self::AgentsLogin => "agents.login",
            Self::McpLocal => "mcp.local",
            Self::DaemonUpdate => "daemon.update",
            Self::DevicesManage => "devices.manage",
        }
    }
}

impl DeviceGrant {
    /// Whether what a call touches is inside the device's folders and harnesses.
    #[must_use]
    pub fn reaches(&self, target: &AskTarget) -> bool {
        if let (Some(folder), Some(folders)) = (&target.folder, &self.folders)
            && !folders.iter().any(|outer| within(folder, outer))
        {
            return false;
        }
        match (&target.harness, &self.harnesses) {
            (Some(harness), Some(harnesses)) => harnesses.contains(harness),
            _ => true,
        }
    }

    /// The decision for one capability on one target: the device's decision,
    /// refused when a scoped capability reaches outside its folders or harnesses.
    #[must_use]
    pub fn decide(&self, capability: Capability, target: &AskTarget) -> Decision {
        let decision = self.decisions.of(capability);
        if decision == Decision::Deny || !capability.scoped() || self.reaches(target) {
            return decision;
        }
        Decision::Deny
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_holds_itself_and_what_is_under_it_by_whole_components() {
        assert!(within("/r", "/r"));
        assert!(within("/r/a/b", "/r"));
        assert!(within("/r/a/", "/r/"));
        assert!(within("/r/./a", "/r"));
        assert!(within("/anything", "/"));
        assert!(!within("/r2", "/r"));
        assert!(!within("/r/../x", "/r"));
        assert!(!within("/", "/r"));
        assert!(!within("r/a", "/r"));
        assert!(!within("/r/a", "r"));
        // A name that starts with two dots is a name, not a step up.
        assert!(within("/r/..a", "/r"));
    }

    #[test]
    fn a_capability_is_named_as_serde_names_it() {
        for capability in Capability::ALL {
            let named = serde_json::to_value(capability).unwrap();
            assert_eq!(named.as_str(), Some(capability.as_str()));
        }
    }

    #[test]
    fn a_path_is_written_as_walked() {
        assert_eq!(normal("/a//b/./c/../d/").as_deref(), Some("/a/b/d"));
        assert_eq!(normal("/..").as_deref(), Some("/"));
        assert_eq!(normal("/").as_deref(), Some("/"));
        assert_eq!(normal("a/b"), None);
    }
}

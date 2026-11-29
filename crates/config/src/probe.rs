//! What resolving harnesses needs to know of the machine, and how an answer reads (the logic
//! without its I/O): which commands to look for, then which version calls to make of the ones
//! found. The adapters ask (`localixd-fs` finds a command on PATH, `localixd-process` runs a
//! version call with its deadline, all at once); their answers make the
//! [`Machine`](crate::resolve::Machine) resolving reads.

use std::collections::{BTreeMap, BTreeSet};

use localixd_harness::definition::{HarnessDefinition, Version};

/// How long a command may take to say its version; past it, the version is not known.
pub const VERSION_TIMEOUT_MS: u64 = 5000;

/// The commands `definitions` bind or require, each asked for once: a bare name is looked for on
/// the daemon's PATH, a name with a `/` is that path, made absolute.
#[must_use]
pub fn commands_to_find(definitions: &[HarnessDefinition]) -> BTreeSet<String> {
    definitions
        .iter()
        .flat_map(|definition| {
            let bound = definition
                .bind
                .iter()
                .flatten()
                .map(|(_, command)| command.as_str());
            let required = definition
                .requires
                .iter()
                .flatten()
                .map(|need| need.command.as_str());
            bound.chain(required).map(str::to_owned)
        })
        .collect()
}

/// The version calls to make, each once: of every required command with a tested version that
/// was found, at the path it was found, with its version arguments (`--version` when none).
#[must_use]
pub fn versions_to_ask(
    definitions: &[HarnessDefinition],
    found: &BTreeMap<String, String>,
) -> BTreeSet<(String, Vec<String>)> {
    definitions
        .iter()
        .flat_map(|definition| definition.requires.iter().flatten())
        .filter(|need| need.tested.is_some())
        .filter_map(|need| {
            let path = found.get(need.command.as_str())?;
            let args = need
                .version_args
                .clone()
                .unwrap_or_else(|| vec!["--version".to_owned()]);
            Some((path.clone(), args))
        })
        .collect()
}

/// The version a version call printed: the first `digits.digits.digits` in what it wrote, when
/// it ended with code 0.
#[must_use]
pub fn version_in(printed: &str, code: i32) -> Option<Version> {
    if code != 0 {
        return None;
    }
    let bytes = printed.as_bytes();
    (0..bytes.len()).find_map(|start| {
        let rest = bytes.get(start..)?;
        let mut at = 0;
        for part in 0..3 {
            let digits = rest
                .get(at..)?
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits == 0 {
                return None;
            }
            at += digits;
            if part < 2 {
                if rest.get(at) != Some(&b'.') {
                    return None;
                }
                at += 1;
            }
        }
        let text = printed.get(start..start + at)?;
        Version::try_from(text).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_version_a_command_printed_when_it_succeeded() {
        let version = |printed| version_in(printed, 0).map(|v| v.as_str().to_owned());
        assert_eq!(version("2.1.330 (My Agent)\n").as_deref(), Some("2.1.330"));
        assert_eq!(version("my-agent-cli 0.171.0").as_deref(), Some("0.171.0"));
        assert_eq!(version("v10.2.3.4").as_deref(), Some("10.2.3"));
        assert_eq!(version("1.2 then 3.4.5").as_deref(), Some("3.4.5"));
        assert_eq!(version("1.2."), None);
        assert_eq!(version_in("2.1.330", 1), None);
    }
}

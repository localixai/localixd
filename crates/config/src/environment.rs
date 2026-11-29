//! What every harness gets from the daemon's environment: what a program needs to run as the
//! person, find their home and reach the network through their proxy. Anything else passes only
//! when the harness's definition names it in `passEnv`, so a harness someone added does not see
//! another vendor's keys.

use std::collections::BTreeMap;

use localixd_harness::definition::EnvPattern;

/// The names every harness sees; a trailing `*` is a prefix.
const BASE: [&str; 19] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_*",
    "TMPDIR",
    "TERM",
    "XDG_*",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
];

fn matches(pattern: &str, name: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == name, |prefix| name.starts_with(prefix))
}

/// The variables of `source` a harness that may also see `pass_env` is given.
#[must_use]
pub fn harness_environment(
    source: &BTreeMap<String, String>,
    pass_env: &[EnvPattern],
) -> BTreeMap<String, String> {
    let passes = |name: &str| {
        BASE.iter().any(|pattern| matches(pattern, name))
            || pass_env
                .iter()
                .any(|pattern| matches(pattern.as_str(), name))
    };
    source
        .iter()
        .filter(|(name, _)| passes(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn passes_the_base_environment_by_pattern() {
        let source = env(&[
            ("XDG_CONFIG_HOME", "x"),
            ("SECRET", "s"),
            ("https_proxy", "p"),
        ]);
        assert_eq!(
            harness_environment(&source, &[]),
            env(&[("XDG_CONFIG_HOME", "x"), ("https_proxy", "p")])
        );
    }

    #[test]
    fn passes_what_the_definition_names_and_nothing_of_another_vendor() {
        let source = env(&[("MY_AGENT_KEY", "a"), ("OTHER_KEY", "o"), ("LC_ALL", "C")]);
        let named = [EnvPattern::try_from("MY_AGENT_*").unwrap()];
        assert_eq!(
            harness_environment(&source, &named),
            env(&[("MY_AGENT_KEY", "a"), ("LC_ALL", "C")])
        );
    }
}

//! Package names as npm and the Python package index write them: which specs are plain names, how
//! one is pinned to a version, and how a name is compared. Hand-written over regular expressions
//! read exactly, so a text is taken or refused as those expressions say.

use crate::entry::is_version;

/// Which package manager runs a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PackageKind {
    /// npm's `npx`.
    Npx,
    /// uv's `uvx`.
    Uvx,
}

impl PackageKind {
    /// The command that runs it, and its name in the registry.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Npx => "npx",
            Self::Uvx => "uvx",
        }
    }
}

/// `[a-z0-9~][a-z0-9._~-]*`: one part of an npm name.
fn npm_part(part: &str) -> bool {
    part.as_bytes().split_first().is_some_and(|(first, rest)| {
        (first.is_ascii_lowercase() || first.is_ascii_digit() || *first == b'~')
            && rest.iter().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'~' | b'-')
            })
    })
}

/// An npm name: an optional `@scope/`, never a leading dash (it would be an option to npx), no
/// path (`^(?:@[a-z0-9~][a-z0-9._~-]*\/)?[a-z0-9~][a-z0-9._~-]*$`).
#[must_use]
pub fn is_npm_name(name: &str) -> bool {
    match name.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, name)| npm_part(scope) && npm_part(name)),
        None => npm_part(name),
    }
}

/// A Python package name with optional extras (`^[A-Za-z0-9][A-Za-z0-9._-]*(?:\[[A-Za-z0-9,._-]+\])?$`).
#[must_use]
pub fn is_pypi_name(spec: &str) -> bool {
    let (name, extras) = match spec.split_once('[') {
        Some((name, rest)) => match rest.strip_suffix(']') {
            Some(extras) => (name, Some(extras)),
            None => return false,
        },
        None => (spec, None),
    };
    let name_ok = name.as_bytes().split_first().is_some_and(|(first, rest)| {
        first.is_ascii_alphanumeric()
            && rest
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    });
    let extras_ok = extras.is_none_or(|extras| {
        !extras.is_empty()
            && extras.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b',' | b'.' | b'_' | b'-')
            })
    });
    name_ok && extras_ok
}

/// Why a package spec is not taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    /// A range, a tag, an option, a path or an address.
    #[error("{} package {} is not a plain package name", .kind.as_str(), quoted(.spec))]
    NotPlain {
        /// Which manager.
        kind: PackageKind,
        /// The spec.
        spec: String,
    },
    /// A version that is not one version.
    #[error("{} package {} is not pinned to one version", .kind.as_str(), quoted(.spec))]
    NotPinned {
        /// Which manager.
        kind: PackageKind,
        /// The spec.
        spec: String,
    },
}

/// `text` as `JSON.stringify` writes it.
#[must_use]
pub fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// A package spec pinned to one version: `name@x.y.z` (or `name==x.y.z` for uvx) as given, or
/// the entry's version appended when it names none. A range or a tag is refused, so what runs is
/// what was looked at.
///
/// # Errors
/// [`SpecError`] for a spec that is not a plain name or not pinned to one version.
pub fn pinned_package(spec: &str, version: &str, kind: PackageKind) -> Result<String, SpecError> {
    let exact = match kind {
        PackageKind::Uvx => spec.find("=="),
        PackageKind::Npx => None,
    };
    let at = exact.or_else(|| spec.rfind('@')).filter(|at| *at > 0);
    let skip = if exact.is_some() { 2 } else { 1 };
    let (name, pinned) = match at {
        Some(at) => (spec.get(..at).unwrap_or(spec), spec.get(at + skip..)),
        None => (spec, None),
    };
    let plain = match kind {
        PackageKind::Npx => is_npm_name(name),
        PackageKind::Uvx => is_pypi_name(name),
    };
    if !plain {
        return Err(SpecError::NotPlain {
            kind,
            spec: spec.to_owned(),
        });
    }
    match pinned {
        None => Ok(format!("{name}@{version}")),
        Some(pinned) if is_version(pinned) => Ok(spec.to_owned()),
        Some(_) => Err(SpecError::NotPinned {
            kind,
            spec: spec.to_owned(),
        }),
    }
}

/// The npm package name of a registry spec, its version dropped; none when it is not a name.
#[must_use]
pub fn npm_name(spec: &str) -> Option<&str> {
    let name = match spec.rfind('@') {
        Some(at) if at > 0 => spec.get(..at)?,
        _ => spec,
    };
    is_npm_name(name).then_some(name)
}

/// The Python package name of a registry spec, its version and extras dropped: what comes before
/// the first `==`, `@` or `[`.
#[must_use]
pub fn pypi_name(spec: &str) -> &str {
    let cut = [spec.find("=="), spec.find('@'), spec.find('[')]
        .into_iter()
        .flatten()
        .min();
    cut.and_then(|cut| spec.get(..cut)).unwrap_or(spec)
}

/// A Python package name compared as the index does: lowercase, any run of `-`, `_` and `.` one dash.
#[must_use]
pub fn pypi_normal(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut in_run = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            if !in_run {
                out.push('-');
            }
            in_run = true;
        } else {
            out.extend(c.to_lowercase());
            in_run = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_pinned_spec_and_appends_the_version_to_a_bare_one() {
        let npx = PackageKind::Npx;
        let uvx = PackageKind::Uvx;
        assert_eq!(
            pinned_package("@scope/agent@2.0.1", "9.9.9", npx).as_deref(),
            Ok("@scope/agent@2.0.1")
        );
        assert_eq!(
            pinned_package("@scope/agent", "9.9.9", npx).as_deref(),
            Ok("@scope/agent@9.9.9")
        );
        assert_eq!(
            pinned_package("agent==0.10.63", "9.9.9", uvx).as_deref(),
            Ok("agent==0.10.63")
        );
        assert_eq!(
            pinned_package("agent[acp]@1.0.0", "9.9.9", uvx).as_deref(),
            Ok("agent[acp]@1.0.0")
        );
    }

    #[test]
    fn refuses_a_range_a_tag_an_option_a_path_or_an_address() {
        for spec in [
            "agent@^1.2.0",
            "agent@latest",
            "-y",
            "--registry=x",
            "./agent",
        ] {
            assert!(
                pinned_package(spec, "1.0.0", PackageKind::Npx).is_err(),
                "{spec}"
            );
        }
        for spec in ["git+https://example.com/a", "agent>=1.0", "agent==1.*"] {
            assert!(
                pinned_package(spec, "1.0.0", PackageKind::Uvx).is_err(),
                "{spec}"
            );
        }
    }

    #[test]
    fn names_and_their_normal_forms() {
        assert_eq!(npm_name("@example/agent@1.2.3"), Some("@example/agent"));
        assert_eq!(npm_name("@example/agent"), Some("@example/agent"));
        assert_eq!(npm_name("Agent"), None);
        assert_eq!(pypi_name("example-agent==1.2.3"), "example-agent");
        assert_eq!(pypi_name("agent[acp]@1.0.0"), "agent");
        assert_eq!(pypi_normal("Example__Agent.x"), "example-agent-x");
    }
}

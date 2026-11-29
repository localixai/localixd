//! An entry of the public ACP agent registry, as far as the daemon reads it. The registry is a
//! third-party format that grows, so fields we do not use are dropped, not refused; every field we
//! do use is checked when read ([`crate::parse`]), because it becomes a command, a download or a
//! folder on this machine. A value of these types is a checked one (api-parse-dont-validate);
//! written back ([`serde::Serialize`]) it reads again as itself, which the registry's cache relies
//! on.

use std::collections::BTreeMap;

use serde::Serialize;

/// The published registry; `LOCALIXD_REGISTRY_URL` points the daemon elsewhere.
pub const REGISTRY_URL: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// The registry's platform targets for binary builds, in the registry's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Platform {
    /// macOS on Apple silicon.
    #[serde(rename = "darwin-aarch64")]
    DarwinAarch64,
    /// macOS on Intel.
    #[serde(rename = "darwin-x86_64")]
    DarwinX86_64,
    /// Linux with glibc on ARM.
    #[serde(rename = "linux-aarch64")]
    LinuxAarch64,
    /// Linux with musl on ARM.
    #[serde(rename = "linux-aarch64-musl")]
    LinuxAarch64Musl,
    /// Linux with glibc on x86-64.
    #[serde(rename = "linux-x86_64")]
    LinuxX86_64,
    /// Linux with musl on x86-64.
    #[serde(rename = "linux-x86_64-musl")]
    LinuxX86_64Musl,
    /// Windows on ARM.
    #[serde(rename = "windows-aarch64")]
    WindowsAarch64,
    /// Windows on x86-64.
    #[serde(rename = "windows-x86_64")]
    WindowsX86_64,
}

impl Platform {
    /// Every platform, in the registry's order.
    pub const ALL: [Self; 8] = [
        Self::DarwinAarch64,
        Self::DarwinX86_64,
        Self::LinuxAarch64,
        Self::LinuxAarch64Musl,
        Self::LinuxX86_64,
        Self::LinuxX86_64Musl,
        Self::WindowsAarch64,
        Self::WindowsX86_64,
    ];

    /// The registry's name for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DarwinAarch64 => "darwin-aarch64",
            Self::DarwinX86_64 => "darwin-x86_64",
            Self::LinuxAarch64 => "linux-aarch64",
            Self::LinuxAarch64Musl => "linux-aarch64-musl",
            Self::LinuxX86_64 => "linux-x86_64",
            Self::LinuxX86_64Musl => "linux-x86_64-musl",
            Self::WindowsAarch64 => "windows-aarch64",
            Self::WindowsX86_64 => "windows-x86_64",
        }
    }

    /// Whether PATH is separated by `;` here.
    #[must_use]
    pub const fn windows(self) -> bool {
        matches!(self, Self::WindowsAarch64 | Self::WindowsX86_64)
    }

    /// The glibc build a musl machine must never fall back to; none for any other platform.
    #[must_use]
    pub const fn glibc_of_musl(self) -> Option<Self> {
        match self {
            Self::LinuxAarch64Musl => Some(Self::LinuxAarch64),
            Self::LinuxX86_64Musl => Some(Self::LinuxX86_64),
            Self::DarwinAarch64
            | Self::DarwinX86_64
            | Self::LinuxAarch64
            | Self::LinuxX86_64
            | Self::WindowsAarch64
            | Self::WindowsX86_64 => None,
        }
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A version that is safe as a folder name: `x.y.z`, with an optional prerelease
/// (`^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(into = "String")]
pub struct EntryVersion(String);

impl EntryVersion {
    /// `text` when it is such a version.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        is_version(text).then(|| Self(text.to_owned()))
    }

    /// The version as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<EntryVersion> for String {
    fn from(version: EntryVersion) -> Self {
        version.0
    }
}

/// Whether `text` is `x.y.z` with an optional `-prerelease`.
#[must_use]
pub fn is_version(text: &str) -> bool {
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    let core_ok = numbers.len() == 3
        && numbers
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    let pre_ok = pre.is_none_or(|pre| {
        !pre.is_empty()
            && pre
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
    });
    core_ok && pre_ok
}

/// A SHA-256 digest in lowercase hexadecimal (the registry may write it in either case).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(into = "String")]
pub struct Sha256(String);

impl Sha256 {
    /// `text` when it is 64 hexadecimal digits, lowercased.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| Self(text.to_ascii_lowercase()))
    }

    /// The digest in lowercase hexadecimal.
    #[must_use]
    pub fn as_hex(&self) -> &str {
        &self.0
    }
}

impl From<Sha256> for String {
    fn from(digest: Sha256) -> Self {
        digest.0
    }
}

/// Environment variables the registry gives a harness, each name `^[A-Z_][A-Z0-9_]*$`.
pub type Env = BTreeMap<String, String>;

/// An npx or uvx package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Package {
    /// The package spec, 1 to 214 characters.
    pub package: String,
    /// Arguments after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    /// Its environment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<Env>,
}

/// One platform's build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    /// Where the build is, on https.
    pub archive: String,
    /// Its SHA-256, when the registry gives one; a build without it is never downloaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Sha256>,
    /// The command in the unpacked build, relative to its folder.
    pub cmd: String,
    /// Arguments after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    /// Its environment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<Env>,
}

/// How an agent is distributed: at least one of the three.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Distribution {
    /// Builds by platform; platforms this daemon does not know are dropped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<BTreeMap<Platform, Target>>,
    /// An npm package run with npx.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npx: Option<Package>,
    /// A Python package run with uvx.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uvx: Option<Package>,
}

/// One agent of the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// The registry's id: any non-empty text (a harness id is checked where one is made).
    pub id: String,
    /// Its name, 1 to 80 characters.
    pub name: String,
    /// Its version.
    pub version: EntryVersion,
    /// What it says of itself, not empty.
    pub description: String,
    /// Where its icon is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// How it is distributed.
    pub distribution: Distribution,
}

impl Entry {
    /// The entry's build for `platform`: exactly its own target, nothing near it.
    #[must_use]
    pub fn binary_for(&self, platform: Option<Platform>) -> Option<&Target> {
        self.distribution.binary.as_ref()?.get(&platform?)
    }
}

/// One entry the registry lists that this daemon cannot read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// Its id, or `?` when it has none.
    pub id: String,
    /// Every problem, `path: what is wrong`, joined by `; `.
    pub problem: String,
}

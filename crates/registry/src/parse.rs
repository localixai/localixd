//! Reading the registry's JSON into checked [`Entry`] values, each field as the registry's schema
//! takes it: unknown fields and unknown platforms dropped, a present field of the wrong kind
//! refused (`null` too, as zod's `.optional()` does), and every problem of an entry said with its
//! path, so one bad entry is set aside with its reasons while the rest are kept.

use std::collections::BTreeMap;

use localixd_harness::text::within;
use localixd_harness::url;
use serde_json::{Map, Value};

use crate::entry::{
    Distribution, Entry, EntryVersion, Env, Package, Platform, Refused, Sha256, Target,
};

/// Why the registry as a whole could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the registry is not a list of agents: {0}")]
pub struct NotAgents(pub String);

/// The registry's entries, and those set aside.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    /// Every entry that reads well, in the registry's order.
    pub entries: Vec<Entry>,
    /// Every entry that does not, in the registry's order.
    pub refused: Vec<Refused>,
}

/// The registry's entries (`{ "agents": [...] }`). One bad entry does not hide the others.
///
/// # Errors
/// [`NotAgents`] when `json` is not an object with an `agents` array.
pub fn parse_registry(json: &Value) -> Result<Parsed, NotAgents> {
    let agents = match json.get("agents") {
        Some(agents) => agents
            .as_array()
            .ok_or_else(|| NotAgents("agents: expected an array".to_owned()))?,
        None if json.is_object() => return Err(NotAgents("agents: required".to_owned())),
        None => return Err(NotAgents("entry: expected an object".to_owned())),
    };
    let mut parsed = Parsed::default();
    for raw in agents {
        match parse_entry(raw) {
            Ok(entry) => parsed.entries.push(entry),
            Err(problem) => parsed.refused.push(Refused {
                id: raw
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
                problem,
            }),
        }
    }
    Ok(parsed)
}

/// The problems of one entry, each `path: what`.
struct Issues(Vec<String>);

impl Issues {
    fn add(&mut self, path: &str, what: &str) {
        let at = if path.is_empty() { "entry" } else { path };
        self.0.push(format!("{at}: {what}"));
    }
}

/// A required or optional string at `path`, held to `rule` (its problem, or none).
fn text(
    value: Option<&Value>,
    path: &str,
    required: bool,
    rule: impl Fn(&str) -> Option<&'static str>,
    issues: &mut Issues,
) -> Option<String> {
    match value {
        None if required => issues.add(path, "required"),
        None => {}
        Some(value) => match value.as_str() {
            Some(text) => match rule(text) {
                None => return Some(text.to_owned()),
                Some(problem) => issues.add(path, problem),
            },
            None => issues.add(path, "expected a string"),
        },
    }
    None
}

fn args(value: Option<&Value>, path: &str, issues: &mut Issues) -> Option<Vec<String>> {
    let Some(items) = value?.as_array() else {
        issues.add(path, "expected an array");
        return None;
    };
    let mut args = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match item.as_str() {
            Some(arg) => args.push(arg.to_owned()),
            None => issues.add(&format!("{path}.{index}"), "expected a string"),
        }
    }
    (args.len() == items.len()).then_some(args)
}

/// `^[A-Z_][A-Z0-9_]*$`.
fn env_name(name: &str) -> bool {
    name.as_bytes().split_first().is_some_and(|(first, rest)| {
        (first.is_ascii_uppercase() || *first == b'_')
            && rest
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_')
    })
}

fn env(value: Option<&Value>, path: &str, issues: &mut Issues) -> Option<Env> {
    let Some(map) = value?.as_object() else {
        issues.add(path, "expected an object");
        return None;
    };
    let before = issues.0.len();
    let mut env = BTreeMap::new();
    for (name, value) in map {
        if !env_name(name) {
            issues.add(&format!("{path}.{name}"), "an environment variable name");
        }
        match value.as_str() {
            Some(text) => {
                env.insert(name.clone(), text.to_owned());
            }
            None => issues.add(&format!("{path}.{name}"), "expected a string"),
        }
    }
    (issues.0.len() == before).then_some(env)
}

fn object<'a>(value: &'a Value, path: &str, issues: &mut Issues) -> Option<&'a Map<String, Value>> {
    let map = value.as_object();
    if map.is_none() {
        issues.add(path, "expected an object");
    }
    map
}

fn package(value: &Value, path: &str, issues: &mut Issues) -> Option<Package> {
    let map = object(value, path, issues)?;
    let before = issues.0.len();
    let spec = text(
        map.get("package"),
        &format!("{path}.package"),
        true,
        |spec| (!within(spec, 1, 214)).then_some("a package of 1 to 214 characters"),
        issues,
    );
    let args = args(map.get("args"), &format!("{path}.args"), issues);
    let env = env(map.get("env"), &format!("{path}.env"), issues);
    (issues.0.len() == before).then_some(Package {
        package: spec?,
        args,
        env,
    })
}

fn https(text: &str) -> Option<&'static str> {
    let ok = url::parse(text).is_some_and(|url| url.scheme == "https");
    (!ok).then_some("an https address")
}

fn target(value: &Value, path: &str, issues: &mut Issues) -> Option<Target> {
    let map = object(value, path, issues)?;
    let before = issues.0.len();
    let archive = text(
        map.get("archive"),
        &format!("{path}.archive"),
        true,
        https,
        issues,
    );
    let sha256 = text(
        map.get("sha256"),
        &format!("{path}.sha256"),
        false,
        |digest| {
            Sha256::parse(digest)
                .is_none()
                .then_some("a SHA-256 digest in hex")
        },
        issues,
    )
    .and_then(|digest| Sha256::parse(&digest));
    let cmd = text(
        map.get("cmd"),
        &format!("{path}.cmd"),
        true,
        |cmd| cmd.is_empty().then_some("a non-empty command"),
        issues,
    );
    let args = args(map.get("args"), &format!("{path}.args"), issues);
    let env = env(map.get("env"), &format!("{path}.env"), issues);
    (issues.0.len() == before).then_some(Target {
        archive: archive?,
        sha256,
        cmd: cmd?,
        args,
        env,
    })
}

fn binary(value: &Value, issues: &mut Issues) -> Option<BTreeMap<Platform, Target>> {
    let map = object(value, "distribution.binary", issues)?;
    let mut known = BTreeMap::new();
    for platform in Platform::ALL {
        let Some(raw) = map.get(platform.as_str()) else {
            continue;
        };
        let path = format!("distribution.binary.{platform}");
        if let Some(built) = target(raw, &path, issues) {
            known.insert(platform, built);
        }
    }
    Some(known)
}

fn distribution(value: Option<&Value>, issues: &mut Issues) -> Option<Distribution> {
    let Some(value) = value else {
        issues.add("distribution", "required");
        return None;
    };
    let map = object(value, "distribution", issues)?;
    let before = issues.0.len();
    let binary = map.get("binary").and_then(|raw| binary(raw, issues));
    let npx = map
        .get("npx")
        .and_then(|raw| package(raw, "distribution.npx", issues));
    let uvx = map
        .get("uvx")
        .and_then(|raw| package(raw, "distribution.uvx", issues));
    if issues.0.len() != before {
        return None;
    }
    if binary.is_none() && npx.is_none() && uvx.is_none() {
        issues.add("distribution", "no distribution");
        return None;
    }
    Some(Distribution { binary, npx, uvx })
}

/// One entry, or every problem it has.
///
/// # Errors
/// Its problems, `path: what` joined by `; `.
pub fn parse_entry(raw: &Value) -> Result<Entry, String> {
    let mut issues = Issues(Vec::new());
    let Some(map) = object(raw, "", &mut issues) else {
        return Err(issues.0.join("; "));
    };
    let id = text(
        map.get("id"),
        "id",
        true,
        |id| id.is_empty().then_some("a non-empty id"),
        &mut issues,
    );
    let name = text(
        map.get("name"),
        "name",
        true,
        |name| (!within(name, 1, 80)).then_some("a name of 1 to 80 characters"),
        &mut issues,
    );
    let version = text(
        map.get("version"),
        "version",
        true,
        |version| {
            EntryVersion::parse(version)
                .is_none()
                .then_some("a version x.y.z")
        },
        &mut issues,
    )
    .and_then(|version| EntryVersion::parse(&version));
    let description = text(
        map.get("description"),
        "description",
        true,
        |text| text.is_empty().then_some("a non-empty description"),
        &mut issues,
    );
    let icon = text(map.get("icon"), "icon", false, |_| None, &mut issues);
    let distribution = distribution(map.get("distribution"), &mut issues);
    match (id, name, version, description, distribution) {
        (Some(id), Some(name), Some(version), Some(description), Some(distribution))
            if issues.0.is_empty() =>
        {
            Ok(Entry {
                id,
                name,
                version,
                description,
                icon,
                distribution,
            })
        }
        _ => Err(issues.0.join("; ")),
    }
}

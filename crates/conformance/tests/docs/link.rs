//! The examples that are not ACP: what the link's HTTP calls and control frames carry, each read
//! by the code that reads it on the daemon (`localixd-link`, the contract's `PairingHello`) or,
//! where only the service reads it, by the rule the daemon holds the service's answer to; and the
//! configuration files, read by `localixd-config` as the daemon reads them.

use localixd_config::access::AccessConfig;
use localixd_config::daemon::DaemonSettings;
use localixd_config::harnesses::UserConfig;
use localixd_contracts::link_e2e::PairingHello;
use localixd_link::report::ReportFacts;
use localixd_link::{LinkUrl, StreamId, open_request};
use serde_json::{Map, Value};

/// The four facts of a machine, in the order the daemon writes them.
const FACTS: [&str; 4] = ["name", "hostname", "version", "home"];

fn object(body: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_str(body) {
        Ok(Value::Object(fields)) => Ok(fields),
        Ok(other) => Err(format!("not an object: {other}")),
        Err(error) => Err(format!("not JSON: {error}")),
    }
}

fn text<'a>(fields: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    fields[name]
        .as_str()
        .ok_or_else(|| format!("{name} is not a string"))
}

/// Exactly these keys, in this order.
fn keys(fields: &Map<String, Value>, names: &[&str]) -> Result<(), String> {
    let had: Vec<&str> = fields.keys().map(String::as_str).collect();
    if had == names {
        Ok(())
    } else {
        Err(format!("keys {had:?}, not {names:?}"))
    }
}

/// The machine's facts, as `ReportFacts` takes them and the header they make.
fn facts(fields: &Map<String, Value>) -> Result<(), String> {
    let [name, hostname, version, home] = FACTS.map(|fact| text(fields, fact));
    let facts =
        ReportFacts::new(name?, hostname?, version?, home?).map_err(|error| error.to_string())?;
    facts.header().map(drop).map_err(|error| error.to_string())
}

fn pair_request(fields: &Map<String, Value>) -> Result<(), String> {
    keys(
        fields,
        &["nameplate", "name", "hostname", "version", "home"],
    )?;
    let nameplate = text(fields, "nameplate")?;
    let hex = nameplate.len() == 32
        && nameplate
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !hex {
        return Err(format!("{nameplate} is not 32 lower-case hex characters"));
    }
    facts(fields)
}

/// A 200 answer as `localixd link` takes it: a link address it dials and a printable token of 16
/// to 4096 characters.
fn pair_answer(fields: &Map<String, Value>) -> Result<(), String> {
    LinkUrl::parse(text(fields, "url")?).map_err(|error| error.to_string())?;
    let token = text(fields, "token")?;
    let printable = token.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if printable && (16..=4096).contains(&token.len()) {
        Ok(())
    } else {
        Err("no usable token".to_owned())
    }
}

fn pair_refusal(fields: &Map<String, Value>) -> Result<(), String> {
    text(fields, "error")?;
    match fields.get("retryAfterSeconds") {
        None => Ok(()),
        Some(wait) if wait.as_f64().is_some_and(|wait| wait > 0.0) => Ok(()),
        Some(wait) => Err(format!("retryAfterSeconds {wait}")),
    }
}

fn open(body: &str) -> Result<(), String> {
    let id = open_request(body).ok_or("no `open` string")?;
    StreamId::parse(&id)
        .map(drop)
        .map_err(|error| format!("{id}: {error}"))
}

fn ticket(fields: &Map<String, Value>) -> Result<(), String> {
    keys(fields, &["ticket", "expires_in"])?;
    let ticket = text(fields, "ticket")?;
    let seconds = fields["expires_in"].as_u64().filter(|seconds| *seconds > 0);
    if ticket.is_empty() || seconds.is_none() {
        return Err("a ticket and its seconds".to_owned());
    }
    Ok(())
}

/// What is wrong with a `json link <shape>` block.
pub(crate) fn check(shape: &str, body: &str) -> Vec<String> {
    let checked = match shape {
        "open" => open(body),
        "pairing-hello" => serde_json::from_str::<PairingHello>(body)
            .map(drop)
            .map_err(|error| error.to_string()),
        _ => object(body).and_then(|fields| match shape {
            "pair-request" => pair_request(&fields),
            "pair-answer" => pair_answer(&fields),
            "pair-refusal" => pair_refusal(&fields),
            "machine-report" => keys(&fields, &FACTS).and_then(|()| facts(&fields)),
            "ticket" => ticket(&fields),
            _ => Err(format!("no link shape {shape}")),
        }),
    };
    checked.err().into_iter().collect()
}

/// What is wrong with a `toml <file>` block, read as the daemon reads that file.
pub(crate) fn config(file: &str, body: &str) -> Vec<String> {
    let read = match file {
        "harnesses" => UserConfig::parse(body).map(drop),
        "daemon" => DaemonSettings::parse(body).map(drop),
        "access" => AccessConfig::parse(body).map(drop),
        _ => return vec![format!("no configuration file {file:?}")],
    };
    read.err()
        .map(|error| format!("{file}.toml: {error}"))
        .into_iter()
        .collect()
}

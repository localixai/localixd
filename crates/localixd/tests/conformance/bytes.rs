//! A file of any bytes written through `_ai.localix/files/write`'s `data` (site/content/docs/protocol.md,
//! "`_ai.localix/files/write`"): the bytes land as they were sent, a read gives the same hash and
//! calls them binary, and a write with two contents or with text that is not base64 is refused.

use std::path::Path;

use localixd_conformance::{Daemon, Failure, Outcome, ensure};
use serde_json::{Value, json};

/// Bytes no text holds: a zero, an invalid UTF-8 lead, every high bit.
const BYTES: &[u8] = &[0x25, 0x50, 0x44, 0x46, 0x00, 0xff, 0xfe, 0x80, 0x0a];

fn root(daemon: &Daemon) -> Result<String, Failure> {
    let real = std::fs::canonicalize(daemon.home().work())
        .map_err(|error| Failure(format!("the work folder: {error}")))?;
    Ok(real.display().to_string())
}

fn refused_as_params(answer: &Value) -> Outcome {
    ensure(answer["error"]["code"] == -32602, || {
        format!("not -32602: {answer}")
    })
}

/// Bytes written as `data`, read back with the hash the write answered; two contents and a text
/// that is not base64 are refused.
pub(crate) fn files_bytes_written_and_read(daemon: &mut Daemon) -> Outcome {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let meta = localixd_contracts::meta::advertisement();
    let hello = json!({ "protocolVersion": 2, "capabilities": { "_meta": meta }, "info": info });
    daemon.request("initialize", &hello)?;
    let root = root(daemon)?;
    let data = localixd_contracts::wire::base64::encode(BYTES);
    let write = json!({ "root": root, "path": "in/a.pdf", "data": data, "base": null });
    let made = daemon.request("_ai.localix/files/write", &write)?;
    let on_disk = std::fs::read(Path::new(&root).join("in/a.pdf"))
        .map_err(|error| Failure(format!("in/a.pdf: {error}")))?;
    ensure(on_disk == BYTES, || format!("written as {on_disk:?}"))?;
    let read = json!({ "root": root, "path": "in/a.pdf" });
    let read = daemon.request("_ai.localix/files/read", &read)?;
    ensure(
        read["result"]["hash"] == made["result"]["hash"] && read["result"]["binary"] == true,
        || format!("{made} then {read}"),
    )?;
    let both = json!({ "root": root, "path": "b", "text": "x", "data": "eA==", "base": null });
    refused_as_params(&daemon.request("_ai.localix/files/write", &both)?)?;
    let bad = json!({ "root": root, "path": "b", "data": "eA=", "base": null });
    refused_as_params(&daemon.request("_ai.localix/files/write", &bad)?)
}

/// The trace's noise (a moment, serde's words for a refusal) and ids (the work folder).
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    (case == "files_bytes_written_and_read").then_some((
        &["/result/modified", "/error/data"][..],
        &["/params/root"][..],
    ))
}

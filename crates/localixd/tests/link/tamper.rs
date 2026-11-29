//! A relay that tampers, or holds a stolen credential, is found out (site/content/docs/link.md, "What the
//! relay sees", "Close codes"), and what it carries stays sealed.

use crate::rig::{LINK_WITHIN, Rig};
use localixd_conformance::serve::write_link;
use localixd_conformance::{Failure, Home, Outcome, Way, ensure};
use localixd_e2e::KeyPair;
use serde_json::json;
use std::sync::Arc;

/// A browser that pinned another key than this daemon's (a swapped static key): `4400
/// key_mismatch`, before anything is answered.
pub(crate) fn link_swapped_static_key(rig: &mut Rig) -> Outcome {
    let (browser, _paired) = rig.paired()?;
    let impostor = KeyPair::generate().map_err(|error| Failure(error.to_string()))?;
    let closed = browser
        .open_pinned(rig.relay.stream()?, &impostor.public())?
        .closed()?;
    ensure(
        closed.code == 4400 && closed.reason == "key_mismatch",
        || format!("another key pinned: {closed:?}"),
    )
}

/// The relay flips one bit of the first sealed frame to the daemon: `4400 e2e_failed`.
pub(crate) fn link_bit_flip(rig: &mut Rig) -> Outcome {
    let (browser, _paired) = rig.paired()?;
    rig.relay.tamper(Some(Arc::new(|way, index, frame: &[u8]| {
        let mut frame = frame.to_vec();
        if way == Way::ToDaemon
            && index == 1
            && let Some(last) = frame.last_mut()
        {
            *last ^= 1;
        }
        vec![frame]
    })));
    let mut opened = browser.open(rig.relay.stream()?)?.served()?;
    let closed = opened
        .try_request("_ai.localix/harnesses/list", &json!({}))?
        .err()
        .ok_or_else(|| Failure("a flipped frame was answered".into()))?;
    ensure(closed.code == 4400 && closed.reason == "e2e_failed", || {
        format!("a flipped bit: {closed:?}")
    })
}

/// A replayed message 1 is answered anew, but nothing can follow it: the first stream's sealed
/// frame on the replay's stream closes it `4400 e2e_failed`.
pub(crate) fn link_replayed_first(rig: &mut Rig) -> Outcome {
    let (browser, _paired) = rig.paired()?;
    let mut recorded = browser.open(rig.relay.stream()?)?.served()?;
    recorded.request("_ai.localix/harnesses/list", &json!({}))?;
    let number = recorded.stream.number();
    let sent: Vec<Vec<u8>> = rig
        .relay
        .seen()
        .into_iter()
        .filter(|seen| seen.stream == number && seen.way == Way::ToDaemon)
        .map(|seen| seen.frame)
        .collect();
    let [first, sealed, ..] = sent.as_slice() else {
        return Err(Failure(format!("{} frames to the daemon", sent.len())));
    };
    let mut replay = rig.relay.stream()?;
    replay.send(first);
    let answered = replay.next(crate::browser::WITHIN)?;
    ensure(
        matches!(answered, localixd_conformance::Received::Frame(_)),
        || format!("the replayed message 1: {answered:?}"),
    )?;
    replay.send(sealed);
    loop {
        if let localixd_conformance::Received::Closed(closed) =
            replay.next(crate::browser::WITHIN)?
        {
            return ensure(closed.code == 4400 && closed.reason == "e2e_failed", || {
                format!("a frame after the replay: {closed:?}")
            });
        }
    }
}

/// A second daemon links with the same `link.token` and its own identity. A browser that pinned
/// the first daemon's key, sent to the second, is refused `4400 key_mismatch` and never served
/// a frame; the first daemon still serves it.
pub(crate) fn link_stolen_credential(rig: &mut Rig) -> Outcome {
    let (browser, _paired) = rig.paired()?;
    let thief = Home::new();
    write_link(&thief, &rig.relay.link_url(), rig.relay.token())?;
    let _thief_serves = rig.serve_in(&thief)?;
    rig.relay.wait_link(2, LINK_WITHIN)?;
    let stolen = rig.relay.stream_via(2)?;
    let number = stolen.number();
    let closed = browser.open(stolen)?.closed()?;
    ensure(
        closed.code == 4400 && closed.reason == "key_mismatch",
        || format!("the thief's daemon: {closed:?}"),
    )?;
    let served = rig
        .relay
        .seen()
        .into_iter()
        .any(|seen| seen.stream == number && seen.way == Way::ToBrowser);
    ensure(!served, || "the thief's daemon sent a frame".into())?;
    let owner = browser.open(rig.relay.stream_via(1)?)?;
    owner.served().map(drop)
}

/// A prompt with a random canary reaches the fake agent and comes back to the browser, and
/// neither the canary nor any method name is in any byte the relay carried.
pub(crate) fn link_canary_sealed(rig: &mut Rig) -> Outcome {
    let (browser, _paired) = rig.paired()?;
    let mut session = browser.open(rig.relay.stream()?)?.served()?;
    let canary = format!("canary-{:016x}-the-relay-never-reads", nonce());
    let cwd = std::fs::canonicalize(rig.home.work())
        .map_err(|error| Failure(error.to_string()))?
        .display()
        .to_string();
    let made = session.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    let id = made["result"]["sessionId"].clone();
    let prompt = json!([{ "type": "text", "text": format!("say {canary}") }]);
    let answered = session.request(
        "session/prompt",
        &json!({ "sessionId": id, "prompt": prompt }),
    )?;
    ensure(answered.get("result").is_some(), || {
        format!("prompt: {answered}")
    })?;
    let echoed = session
        .daemon_messages()
        .any(|message| message.to_string().contains(&canary));
    ensure(echoed, || "the canary never came back".into())?;
    let carried: Vec<u8> = rig
        .relay
        .seen()
        .into_iter()
        .flat_map(|seen| seen.frame)
        .collect();
    for secret in [
        canary.as_str(),
        "session/prompt",
        "session/new",
        "initialize",
        "jsonrpc",
    ] {
        let found = carried
            .windows(secret.len())
            .any(|window| window == secret.as_bytes());
        ensure(!found, || {
            format!("the relay carried {secret:?} in the clear")
        })?;
    }
    Ok(())
}

/// A fresh number for the canary: the random source std's hasher seeds from.
fn nonce() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos()),
    );
    hasher.finish()
}

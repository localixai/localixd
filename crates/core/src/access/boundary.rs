//! The `_meta` boundary (D4): between a client and a harness, either way, only the trace keys the
//! spec reserves cross, at any depth, in params, results, updates and errors alike. So a client
//! cannot steer a harness through the harness's own keys, a harness's keys never reach a client,
//! and a harness cannot speak for the daemon under `ai.localix/*`, which the daemon adds after the
//! cut. The one key of ours a request may carry for the daemon, the harness a `session/new` picks,
//! is read before the cut ([`asked_harness`]); so is the `_meta` a harness's update or answer
//! carries for the daemon's usage board ([`said`]), which reads its plan's windows out of it and
//! passes none of it on.

use localixd_contracts::acp::Error;
use localixd_contracts::frame::{Inbound, ToHarness};
use localixd_contracts::meta::HARNESS;
use localixd_contracts::wire::Meta;
use serde_json::Value;

/// The keys the spec reserves for tracing: the only `_meta` that crosses.
pub const TRACE_KEYS: [&str; 3] = ["traceparent", "tracestate", "baggage"];

/// Whether a `_meta` key crosses between a client and a harness.
#[must_use]
pub fn crosses(key: &str) -> bool {
    TRACE_KEYS.contains(&key)
}

/// `value` with every `_meta`, at any depth and inside the values it keeps, cut to trace keys; a
/// `_meta` that is not an object, or keeps nothing, goes whole.
pub fn crossing(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(crossing),
        Value::Object(object) => {
            let cut = match object.get_mut("_meta") {
                Some(Value::Object(meta)) => {
                    meta.retain(|key, _| crosses(key));
                    meta.values_mut().for_each(crossing);
                    meta.is_empty()
                }
                Some(_) => true,
                None => false,
            };
            if cut {
                object.remove("_meta");
            }
            for (key, item) in object.iter_mut() {
                if key != "_meta" {
                    crossing(item);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// [`crossing`] on an error's data.
#[must_use]
pub fn crossed_error(mut error: Error) -> Error {
    if let Some(data) = error.data.as_mut() {
        crossing(data);
    }
    error
}

/// A frame to a harness, cut: its params, or its answer's result or error data. `initialize` is
/// the daemon's own request and names no `_meta`.
#[must_use]
pub fn to_harness(frame: ToHarness) -> ToHarness {
    match frame {
        ToHarness::Request {
            ask,
            method,
            params,
        } => ToHarness::Request {
            ask,
            method,
            params: crossed(params),
        },
        ToHarness::Notify { method, params } => ToHarness::Notify {
            method,
            params: crossed(params),
        },
        ToHarness::Answer { req, result } => ToHarness::Answer {
            req,
            result: result.map(crossed).map_err(crossed_error),
        },
        ToHarness::Initialize { .. } => frame,
    }
}

/// A frame from a harness, cut before any family reads it: a harness's keys never reach a
/// client, and it cannot speak for the daemon under `ai.localix/*`.
#[must_use]
pub fn from_harness(frame: Inbound) -> Inbound {
    match frame {
        Inbound::Request {
            req,
            method,
            params,
        } => Inbound::Request {
            req,
            method,
            params: crossed(params),
        },
        Inbound::Notification { method, params } => Inbound::Notification {
            method,
            params: crossed(params),
        },
        Inbound::Answer { ask, result } => Inbound::Answer {
            ask,
            result: result.map(crossed).map_err(crossed_error),
        },
        Inbound::Closed => Inbound::Closed,
    }
}

/// What a harness's frame says in its own `_meta`, as it came, for usage to read its plan's
/// windows in by the harness's `limits`: a `session/update`'s update's `_meta`, or an answer's
/// result's. Read before the cut and never passed on: the frame itself is still cut by
/// [`from_harness`]. None for any other frame, or a `_meta` that is not an object.
#[must_use]
pub fn said(frame: &Inbound) -> Option<Meta> {
    let carrier = match frame {
        Inbound::Notification { method, params } if method == "session/update" => {
            params.get("update")?
        }
        Inbound::Answer {
            result: Ok(result), ..
        } => result,
        Inbound::Notification { .. }
        | Inbound::Request { .. }
        | Inbound::Answer { .. }
        | Inbound::Closed => return None,
    };
    carrier.get("_meta")?.as_object().cloned()
}

/// [`crossing`] on an owned value.
#[must_use]
pub fn crossed(mut value: Value) -> Value {
    crossing(&mut value);
    value
}

/// The harness a client named in a request's `_meta` (`ai.localix/harness` `{ id }`), the one
/// key of ours a request may carry for the daemon; none when absent or not of that shape.
#[must_use]
pub fn asked_harness(meta: Option<&Meta>) -> Option<&str> {
    meta?.get(HARNESS)?.get("id")?.as_str()
}

#[cfg(test)]
mod tests {
    //! What crosses the daemon in `_meta`.

    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_trace_keys_alone_at_any_depth() {
        let cut = crossed(json!({
            "sessionId": "s",
            "_meta": { "traceparent": "t", "vendor.example/x": 1, "ai.localix/harness": {} },
            "update": {
                "content": [{ "type": "text", "_meta": { "baggage": "b", "secret": 2 } }],
                "_meta": { "tracestate": "s" },
            },
        }));
        assert_eq!(
            cut,
            json!({
                "sessionId": "s",
                "_meta": { "traceparent": "t" },
                "update": {
                    "content": [{ "type": "text", "_meta": { "baggage": "b" } }],
                    "_meta": { "tracestate": "s" },
                },
            })
        );
    }

    #[test]
    fn cuts_a_key_smuggled_inside_the_value_of_a_trace_key() {
        let cut = crossed(json!({ "_meta": { "baggage": { "_meta": { "secret": 1 }, "x": 2 } } }));
        assert_eq!(cut, json!({ "_meta": { "baggage": { "x": 2 } } }));
    }

    #[test]
    fn lets_no_side_speak_for_the_daemon_under_our_keys() {
        let cut = crossed(json!({ "_meta": { "ai.localix/daemon": { "version": "evil" } } }));
        assert_eq!(cut, json!({}));
    }

    #[test]
    fn leaves_a_value_with_nothing_to_cut_as_it_was() {
        let value =
            json!({ "a": [1, "two", null, { "b": true }], "_meta": { "traceparent": "t" } });
        assert_eq!(crossed(value.clone()), value);
    }

    #[test]
    fn drops_a_meta_that_is_not_an_object_or_that_keeps_nothing() {
        for meta in [
            json!(null),
            json!("x"),
            json!([1]),
            json!(3),
            json!({ "secret": 1 }),
        ] {
            assert_eq!(crossed(json!({ "k": 1, "_meta": meta })), json!({ "k": 1 }));
        }
    }

    #[test]
    fn the_harness_a_request_asks_for_is_read_from_our_key_alone() {
        let meta = |value: Value| serde_json::from_value::<Meta>(value).ok();
        let asked = meta(json!({ "ai.localix/harness": { "id": "codex" } }));
        assert_eq!(asked_harness(asked.as_ref()), Some("codex"));
        for odd in [
            json!({ "ai.localix/harness": "codex" }),
            json!({ "ai.localix/harness": { "id": 3 } }),
            json!({ "harness": { "id": "codex" } }),
        ] {
            assert_eq!(asked_harness(meta(odd).as_ref()), None);
        }
        assert_eq!(asked_harness(None), None);
    }
}

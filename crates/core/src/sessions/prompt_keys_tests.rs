//! Prompts by their key, case by case.

use localixd_contracts::frame::ReqId;
use serde_json::json;

use super::*;
use crate::ConnId;

fn said(message: &str) -> Value {
    json!({ "sessionUpdate": "user_message", "messageId": message, "content": [{ "type": "text", "text": "words the harness chose" }] })
}

fn key_of(update: &Value) -> Option<Value> {
    update.pointer("/_meta/ai.localix~1prompt").cloned()
}

fn echoed(keys: &mut PromptKeys, session: &SessionId, message: &str) -> Value {
    let mut update = said(message);
    keys.echo(session, &mut update);
    update
}

fn caller(req: u64) -> Caller {
    Caller {
        conn: ConnId::new(1),
        req: ReqId::new(req),
    }
}

fn s(id: &str) -> SessionId {
    SessionId::new(id.to_owned())
}

#[test]
fn a_prompt_sent_again_is_answered_as_the_first_never_put_again() {
    let mut keys = PromptKeys::default();
    assert_eq!(keys.once(&s("s"), "k", caller(1)), Once::Put);
    assert_eq!(keys.once(&s("s"), "k", caller(2)), Once::Wait);
    let answer = json!({ "messageId": "m1" });
    assert_eq!(
        keys.answered(&s("s"), "k", &Ok(answer.clone())),
        vec![caller(2)]
    );
    assert_eq!(keys.once(&s("s"), "k", caller(3)), Once::Answered(answer));
    assert_eq!(keys.once(&s("t"), "k", caller(4)), Once::Put);
}

#[test]
fn a_refused_prompt_leaves_no_key_sent_again_it_is_put_again() {
    let mut keys = PromptKeys::default();
    assert_eq!(keys.once(&s("s"), "k", caller(1)), Once::Put);
    assert_eq!(keys.once(&s("s"), "k", caller(2)), Once::Wait);
    let waiters = keys.answered(&s("s"), "k", &Err(Error::internal_error()));
    assert_eq!(waiters, vec![caller(2)]);
    assert_eq!(keys.once(&s("s"), "k", caller(3)), Once::Put);
}

#[test]
fn keeps_the_most_recent_keys_per_session_and_sessions() {
    let mut keys = PromptKeys::new(KeyLimits {
        per_session: 2,
        sessions: 2,
    });
    let mut puts = 0;
    let mut send = |keys: &mut PromptKeys, session: &str, key: &str| {
        if keys.once(&s(session), key, caller(0)) == Once::Put {
            puts += 1;
            keys.answered(
                &s(session),
                key,
                &Ok(json!({ "messageId": format!("m{puts}") })),
            );
        }
    };
    for key in ["a", "b", "c"] {
        send(&mut keys, "s", key);
    }
    send(&mut keys, "s", "a");
    send(&mut keys, "t", "x");
    send(&mut keys, "u", "x");
    send(&mut keys, "s", "c");
    drop(send);
    assert_eq!(puts, 7);
}

#[test]
fn an_echo_carries_the_key_of_the_prompt_it_reports_before_the_answer_or_after() {
    let mut keys = PromptKeys::default();
    let session = s("s");
    keys.taking(&session, "k1");
    let key = |name: &str| Some(json!({ "idempotencyKey": name }));
    assert_eq!(key_of(&echoed(&mut keys, &session, "m1")), key("k1"));
    keys.took(&session, "k1", "m1");
    assert_eq!(key_of(&echoed(&mut keys, &session, "m1")), key("k1"));
    assert_eq!(key_of(&echoed(&mut keys, &session, "m2")), None);
    keys.taking(&session, "k2");
    keys.took(&session, "k2", "m3");
    assert_eq!(key_of(&echoed(&mut keys, &session, "m3")), key("k2"));
    assert_eq!(key_of(&echoed(&mut keys, &s("t"), "m3")), None);
}

#[test]
fn two_prompts_in_flight_the_answer_corrects_an_echo_bound_to_the_other() {
    let mut keys = PromptKeys::default();
    let session = s("s");
    keys.taking(&session, "a");
    keys.taking(&session, "b");
    echoed(&mut keys, &session, "mb");
    keys.took(&session, "b", "mb");
    let key = |name: &str| Some(json!({ "idempotencyKey": name }));
    assert_eq!(key_of(&echoed(&mut keys, &session, "mb")), key("b"));
    assert_eq!(key_of(&echoed(&mut keys, &session, "ma")), key("a"));
}

#[test]
fn a_refused_prompt_reports_nothing_the_next_message_is_not_its() {
    let mut keys = PromptKeys::default();
    let session = s("s");
    keys.taking(&session, "k");
    keys.dropped(&session, "k");
    assert_eq!(key_of(&echoed(&mut keys, &session, "m")), None);
    keys.forget(&session);
}

#[test]
fn one_not_reported_is_said_by_the_daemon_and_not_sent_again_later() {
    let mut keys = PromptKeys::default();
    let session = s("s");
    keys.taking(&session, "k");
    assert!(!keys.took(&session, "k", "m1"));
    let late = echoed(&mut keys, &session, "m1");
    assert_eq!(key_of(&late), Some(json!({ "idempotencyKey": "k" })));
    assert!(keys.said_by_daemon(&session, &late));
    assert!(!keys.said_by_daemon(&session, &said("other")));
}

#[test]
fn one_the_harness_reported_before_taking_it_is_its_own() {
    let mut keys = PromptKeys::default();
    let session = s("s");
    keys.taking(&session, "k");
    assert_eq!(
        key_of(&echoed(&mut keys, &session, "m1")),
        Some(json!({ "idempotencyKey": "k" }))
    );
    assert!(keys.took(&session, "k", "m1"));
    assert!(!keys.said_by_daemon(&session, &said("m1")));
}

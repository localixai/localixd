//! A harness's form or link tied to an `auth/login` it was passed (`sessions/tied.rs`): put to
//! the one client the call was made for, under that client's number for its call, its answer
//! back to the harness; anything else refused. The properties run a seeded script of questions,
//! answers, clients failing them and the harness ending against a model of who must answer what
//! (V1).

use localixd_contracts::frame::{AskId, ToHarness};
use proptest::prelude::*;

use super::*;
use crate::effect::Effect;
use crate::machine::HarnessCaller;
use crate::sessions::Sessions;
use crate::{Takes, harnesses};

/// Both clients take forms and links; client 1 may sign in, client 2 may not.
fn world_taking() -> World {
    let mut world = world();
    for conn in [1, 2] {
        let takes = Takes {
            form: true,
            url: true,
        };
        world.peers.taking(ConnId::new(conn), takes);
    }
    world
}

/// Four `auth/login` calls to harness `a`: 1, 2 and 3 from client 1, 4 from client 2 (its grant
/// changed since, so it may no longer sign in). The harness's conn, and each call's ask to it.
fn logins(world: &mut World) -> (HarnessConn, Vec<AskId>) {
    call(
        &mut Auth,
        world,
        1,
        "auth/login",
        json!({ "methodId": "link" }),
    );
    let (conn, sent) = started(world, json!({}));
    let mut asks: Vec<AskId> = sent.iter().filter_map(asked).collect();
    for req in 2..=4 {
        let Parsed::Mine(Ok(login)) = Call::parse("auth/login", json!({ "methodId": "link" }))
        else {
            panic!("not a sign-in call");
        };
        let from = Caller {
            conn: ConnId::new(if req == 4 { 2 } else { 1 }),
            req: ReqId::new(req),
        };
        Auth.call(world, from, login);
    }
    asks.extend(std::mem::take(&mut world.out).iter().filter_map(|effect| {
        let Effect::Harness(_, frame) = effect else {
            return None;
        };
        asked(frame)
    }));
    (conn, asks)
}

fn asked(frame: &ToHarness) -> Option<AskId> {
    let ToHarness::Request { ask, .. } = frame else {
        return None;
    };
    Some(*ask)
}

/// The harness asks a question of `mode` naming `request` (the adapter's number for it).
fn question(
    sessions: &mut Sessions,
    world: &mut World,
    from: HarnessCaller,
    request: &Value,
    mode: &str,
) {
    let params = if mode == "url" {
        json!({ "requestId": request, "mode": "url", "elicitationId": format!("e{}", from.req.get()), "url": "https://example.com", "message": "Open" })
    } else {
        json!({ "requestId": request, "mode": "form", "message": "Code", "requestedSchema": { "type": "object", "properties": {} } })
    };
    let Ok(crate::route::HarnessCall::Sessions(call)) =
        crate::route::HarnessCall::parse("elicitation/create", params)
    else {
        panic!("not read as a question");
    };
    sessions.harness_call(world, from, call);
}

/// What the step sent: questions to clients (conn, ask, params) and answers to the harness.
type Sent = (
    Vec<(ConnId, AskId, Value)>,
    Vec<(ReqId, Result<Value, i32>)>,
);

fn sent(world: &mut World) -> Sent {
    let (mut asked, mut answered) = (Vec::new(), Vec::new());
    for effect in std::mem::take(&mut world.out) {
        if let Effect::Client(conn, ToClient::Ask { ask, params, .. }) = effect {
            asked.push((conn, ask, params));
        } else if let Effect::Harness(_, ToHarness::Answer { req, result }) = effect {
            answered.push((req, result.map_err(|error| i32::from(error.code))));
        }
    }
    (asked, answered)
}

/// A client's answer to the question `ask`, or its failure (it left).
fn reply(sessions: &mut Sessions, world: &mut World, ask: AskId, result: Result<Value, ()>) {
    let waiting = world.asks.remove(&ask).unwrap().waiting;
    let machine::Waiting::Sessions(waiting) = waiting else {
        panic!("not the sessions' wait");
    };
    let result = result.map_err(|()| localixd_contracts::acp::Error::internal_error());
    sessions.answered(world, waiting, Reply::Rpc(result));
}

#[test]
fn a_link_and_a_form_tied_to_a_sign_in_reach_its_client_and_come_back() {
    let mut world = world_taking();
    let mut sessions = Sessions::default();
    let (conn, asks) = logins(&mut world);
    let from = HarnessCaller {
        conn,
        req: ReqId::new(1),
    };
    question(
        &mut sessions,
        &mut world,
        from,
        &json!(asks[1].get()),
        "url",
    );
    let (asked, answered) = sent(&mut world);
    assert_eq!(answered, Vec::new());
    let [(to, ask, params)] = asked.as_slice() else {
        panic!("not one question: {asked:?}");
    };
    assert_eq!(*to, ConnId::new(1));
    assert_eq!(
        params["requestId"], 2,
        "the client's own number for its call"
    );
    reply(
        &mut sessions,
        &mut world,
        *ask,
        Ok(json!({ "action": "accept" })),
    );
    let (_, answered) = sent(&mut world);
    assert_eq!(
        answered,
        [(ReqId::new(1), Ok(json!({ "action": "accept" })))]
    );

    let note = json!({ "elicitationId": "e1" });
    let Some(Ok(HarnessNote::Sessions(note))) = HarnessNote::parse("elicitation/complete", note)
    else {
        panic!("not read as a completion");
    };
    sessions.harness_note(&mut world, conn, note);
    assert_eq!(
        told(&mut world),
        [(
            ConnId::new(1),
            "elicitation/complete".to_owned(),
            json!({ "elicitationId": "e1" })
        )]
    );
}

#[test]
fn a_question_tied_to_no_call_of_a_client_or_one_it_may_not_make_is_refused() {
    let mut world = world_taking();
    let mut sessions = Sessions::default();
    let (conn, asks) = logins(&mut world);
    let unknown = [json!("unknown"), json!(9999), json!(asks[3].get())];
    for (n, request) in (1..).zip(unknown) {
        let from = HarnessCaller {
            conn,
            req: ReqId::new(n),
        };
        question(&mut sessions, &mut world, from, &request, "form");
        let (asked, answered) = sent(&mut world);
        assert_eq!(asked, Vec::new());
        assert_eq!(answered, [(ReqId::new(n), Err(-32602))]);
    }
}

/// One step of a script.
#[derive(Debug, Clone)]
enum Step {
    /// The harness asks, naming login `0..4`'s call (or, past them, a number it never was sent).
    Ask { login: usize, url: bool },
    /// The client answers its oldest open question.
    Answer,
    /// The client fails its oldest open question (it left).
    Leave,
    /// The harness's process ends.
    End,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..5usize, any::<bool>()).prop_map(|(login, url)| Step::Ask { login, url }),
        2 => Just(Step::Answer),
        1 => Just(Step::Leave),
        1 => Just(Step::End),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x71ed_a5c5),
        cases: 256,
        ..ProptestConfig::default()
    })]

    /// Every question the harness asks is answered once: put through to client 1 when it names
    /// one of client 1's calls, then the client's answer or `cancel`; refused at once otherwise;
    /// once the harness ended, what was still open is taken back from the client and never
    /// answered.
    #[test]
    fn each_tied_question_is_answered_once(steps in prop::collection::vec(step(), 1..40)) {
        let mut world = world_taking();
        let mut sessions = Sessions::default();
        let (conn, asks) = logins(&mut world);
        let mut open: Vec<(ReqId, AskId)> = Vec::new();
        let mut answers: BTreeMap<ReqId, u32> = BTreeMap::new();
        let mut ended = false;
        for (n, step) in (1..).zip(steps) {
            match step {
                Step::Ask { login, url } if !ended => {
                    let from = HarnessCaller { conn, req: ReqId::new(n) };
                    let request = asks.get(login).map_or(json!(10_000), |ask| json!(ask.get()));
                    question(&mut sessions, &mut world, from, &request, if url { "url" } else { "form" });
                    let (asked, answered) = sent(&mut world);
                    if login < 3 {
                        prop_assert!(answered.is_empty());
                        prop_assert_eq!(asked.len(), 1);
                        prop_assert_eq!(asked[0].0, ConnId::new(1));
                        prop_assert_eq!(&asked[0].2["requestId"], &json!(login + 1));
                        open.push((from.req, asked[0].1));
                    } else {
                        prop_assert!(asked.is_empty());
                        prop_assert_eq!(answered, vec![(from.req, Err(-32602))]);
                        *answers.entry(from.req).or_default() += 1;
                    }
                }
                Step::Answer | Step::Leave if !open.is_empty() => {
                    let (req, ask) = open.remove(0);
                    let leaves = matches!(step, Step::Leave);
                    let result = if leaves { Err(()) } else { Ok(json!({ "action": "decline" })) };
                    reply(&mut sessions, &mut world, ask, result);
                    let (_, answered) = sent(&mut world);
                    let expected = json!({ "action": if leaves { "cancel" } else { "decline" } });
                    prop_assert_eq!(answered, vec![(req, Ok(expected))]);
                    *answers.entry(req).or_default() += 1;
                }
                Step::End if !ended => {
                    ended = true;
                    let event = machine::Event::Pool(harnesses::Event::Ended(id("a")));
                    sessions.event(&mut world, &event);
                    let withdrawn: Vec<AskId> = std::mem::take(&mut world.out)
                        .into_iter()
                        .filter_map(|effect| {
                            let Effect::Client(_, ToClient::Withdraw(ask)) = effect else {
                                return None;
                            };
                            Some(ask)
                        })
                        .collect();
                    let open_asks: Vec<AskId> = open.drain(..).map(|(_, ask)| ask).collect();
                    prop_assert_eq!(withdrawn, open_asks);
                }
                Step::Ask { .. } | Step::Answer | Step::Leave | Step::End => {}
            }
        }
        prop_assert!(answers.values().all(|times| *times == 1));
    }
}
